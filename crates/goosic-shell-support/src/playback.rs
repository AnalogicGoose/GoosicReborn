//! The playback decisions a shell makes that Rust's authority does not.
//!
//! `goosic-core` decides who may play. What is here is everything a shell decides around that:
//! which queue position plays next, whether a requested seek or volume is meaningful, when a
//! pending seek has settled, whether a renderer's report is worth believing before it is
//! forwarded, when a finished track should advance, when the page has stopped delivering a song
//! the listener wanted, how a fresh page's volume is reconciled with the user's, and how rapid
//! preference changes are coalesced. In the Swift shell every one of
//! these lived inside `GoosicAppModel`, reachable only by constructing the whole model.

use std::time::{Duration, Instant};

use goosic_protocol::{Owner, PlaybackState, PreferencesPatch};

use crate::catalog::Track;
use crate::navigation::RepeatMode;

/// How long the scrubber shows a requested seek before trusting the player's position again.
pub const SEEK_SETTLE_WINDOW: Duration = Duration::from_secs(1);

/// How close a confirmed position must be to a requested seek for the seek to count as landed.
pub const SEEK_LANDED_TOLERANCE_SECONDS: f64 = 1.5;

/// How long rapid preference changes are coalesced before one save is sent.
pub const PREFERENCE_SAVE_DELAY: Duration = Duration::from_secs(1);

/// The queue position to play after `index`, honouring shuffle and repeat.
///
/// `wrapping` is true for a deliberate Next, which should move rather than do nothing at the end
/// of the queue, and false for a track ending on its own, which stops so radio can take over.
/// `pick(n)` must return a position in `0..n`; the shell supplies randomness, which keeps this
/// testable and keeps a randomness dependency out of the crate. [`random_index`] is a fine
/// default.
pub fn index_after(
    index: usize,
    count: usize,
    repeat: RepeatMode,
    shuffle: bool,
    wrapping: bool,
    pick: impl FnOnce(usize) -> usize,
) -> Option<usize> {
    if count == 0 || index >= count {
        return None;
    }
    if repeat == RepeatMode::One && !wrapping {
        return Some(index);
    }
    if shuffle {
        if count == 1 {
            return (repeat == RepeatMode::All || wrapping).then_some(index);
        }
        // Any position but the current one, so shuffle never repeats a track back to back. The
        // Swift shell drew until it missed; drawing from the other positions directly gives the
        // same distribution and cannot spin.
        let candidate = pick(count - 1) % (count - 1);
        return Some(if candidate >= index {
            candidate + 1
        } else {
            candidate
        });
    }
    let next = index + 1;
    if next < count {
        return Some(next);
    }
    (repeat == RepeatMode::All || wrapping).then_some(0)
}

/// Previous restarts the first track unless repeat-all explicitly permits wrapping.
/// A missing current entry has no neighbours.
pub fn index_before(index: usize, count: usize, repeat: RepeatMode) -> Option<usize> {
    if count == 0 || index >= count {
        return None;
    }
    Some(if index > 0 {
        index - 1
    } else if repeat == RepeatMode::All {
        count - 1
    } else {
        0
    })
}

/// An ad's final media state can outlive its DOM marker. Suppress end detection until content
/// plays again, and request play once if the handoff leaves content paused. A listener's pause
/// always wins. This state is reset for each load and never seeks or skips an advertisement.
#[derive(Debug, Default, Clone, Copy)]
pub struct AdPlaybackRecovery {
    pub awaiting_content: bool,
    /// Play has been asked for once since the advertisement ended; it is not asked again.
    pub resume_requested: bool,
}

impl AdPlaybackRecovery {
    pub fn observe(&mut self, advertisement: bool, state: &str, listener_paused: bool) -> bool {
        if advertisement {
            self.awaiting_content = true;
            self.resume_requested = false;
            return false;
        }
        if state == "playing" {
            self.awaiting_content = false;
            self.resume_requested = false;
            return false;
        }
        if self.awaiting_content && state == "paused" && !listener_paused && !self.resume_requested
        {
            self.resume_requested = true;
            return true;
        }
        false
    }
}

/// How long the page's clock may stand still, while it says it is playing, before Goosic says the
/// song has stopped arriving. Ordinary buffering recovers well inside this.
pub const STALL_AFTER: Duration = Duration::from_secs(12);

/// How long a pause nobody asked for must last before it counts as the page stopping on its own.
/// A fresh page loads paused and is nudged once, which takes well under this.
pub const UNREQUESTED_PAUSE_AFTER: Duration = Duration::from_secs(5);

/// How long a page that should be sounding may report nothing at all before it is taken for dead.
/// It reports twice a second for as long as it has a player, also while it buffers.
pub const SILENT_AFTER_SECONDS: f64 = 15.0;

/// Playback the listener wanted that the official page stopped delivering.
///
/// YouTube can stop sending a song partway through: its stream switches to a status that carries
/// no media, the page's clock stops, and soon after the page empties its player and calls itself
/// paused. Nothing in the page reports that as an error, so without this a shell shows "Paused"
/// for a song the listener never paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackInterruption {
    /// The page says it is playing, but its clock has not moved for [`STALL_AFTER`], or it has
    /// said nothing for [`SILENT_AFTER_SECONDS`].
    Stalled,
    /// The page stopped, or emptied itself, without the listener pausing it.
    StoppedByPage,
}

impl PlaybackInterruption {
    /// What the listener is told, short enough for a player bar's status line. The cause is
    /// YouTube's, and the way back is choosing the song again, because a page that has emptied its
    /// player does not answer play. An advertisement is named as what stopped, and recovering
    /// never skips it.
    pub fn message(self, is_advertisement: bool) -> &'static str {
        match (self, is_advertisement) {
            (_, true) => "The ad stalled. Choose the song again.",
            (Self::Stalled, false) => "YouTube stalled. Choose the song again.",
            (Self::StoppedByPage, false) => "YouTube stopped. Choose the song again.",
        }
    }

    /// Whether the page only paused, and still holds the song for Play to go on with. Pausing from
    /// the system's own media controls looks like this where they are the web player's, and so does
    /// its "still listening?" prompt. A page that emptied its player reports no length.
    pub fn only_paused(self, duration: f64) -> bool {
        self == Self::StoppedByPage && duration > 0.0
    }

    /// [`PlaybackInterruption::message`], for a shell that knows the last sample's `duration`: a
    /// pause is not called a stop.
    pub fn message_for(self, is_advertisement: bool, duration: f64) -> &'static str {
        if self.only_paused(duration) && !is_advertisement {
            "YouTube paused. Press Play again."
        } else {
            self.message(is_advertisement)
        }
    }
}

/// A sample as [`PlaybackWatch`] needs to see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchSample<'a> {
    pub state: &'a str,
    pub position: f64,
    pub duration: f64,
    pub is_advertisement: bool,
    /// The listener paused, through Goosic or its system media controls.
    pub listener_paused: bool,
    /// Goosic has asked the page to pause and is waiting for it to confirm.
    pub pause_requested: bool,
}

/// Notices when the official page stops delivering playback the listener wanted.
///
/// Feed it every believed sample with [`PlaybackWatch::observe`], and [`PlaybackWatch::reset`] it
/// for each new load. It decides nothing about authority and requests nothing from the page: it
/// only tells the shell when to say that playback stopped, and when that is no longer true.
///
/// A page whose process died sends no sample to observe, so a shell also calls
/// [`PlaybackWatch::silent`] about once a second while the song should be sounding.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlaybackWatch {
    last_position: Option<f64>,
    progress_at: Option<Instant>,
    unrequested_pause_since: Option<Instant>,
    /// Whether this load's clock has been seen running. A page still loading can call itself
    /// playing at zero and then sit paused there for as long as loading takes, and that is not the
    /// page stopping.
    played: bool,
    /// Seconds since the page last reported.
    silence: f64,
    current: Option<PlaybackInterruption>,
}

/// What one sample changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchChange {
    Unchanged,
    /// Playback has just been found interrupted; say so once.
    Interrupted(PlaybackInterruption),
    /// An interruption is over: the clock moved again, or the listener took over.
    Recovered,
}

impl PlaybackWatch {
    /// Forgets everything, for a new load.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The interruption in force, if any.
    pub fn interruption(&self) -> Option<PlaybackInterruption> {
        self.current
    }

    /// The page reported, whatever it said. Called as a report arrives, not once it is acknowledged:
    /// a slow service is not a dead page.
    pub fn reported(&mut self) {
        self.silence = 0.0;
    }

    /// `passed` more seconds went by. Answers whether the page has been silent for so long that it
    /// is taken for dead, which is a stall. A step longer than a computer that is awake takes
    /// starts the count over, so that the page has its time after waking too.
    pub fn silent(&mut self, passed: f64) -> bool {
        if passed > LONGEST_STEP_SECONDS {
            self.silence = 0.0;
            return false;
        }
        self.silence += passed;
        if self.silence < SILENT_AFTER_SECONDS {
            return false;
        }
        self.current = Some(PlaybackInterruption::Stalled);
        true
    }

    pub fn observe(&mut self, sample: &WatchSample, now: Instant) -> WatchChange {
        let finished = has_finished(
            sample.state,
            sample.position,
            sample.duration,
            sample.listener_paused,
        );
        let moved = match self.last_position {
            Some(last) => (sample.position - last).abs() > 0.2,
            None => true,
        };
        if moved {
            self.last_position = Some(sample.position);
            self.progress_at = Some(now);
        }
        if sample.state != "playing" || sample.listener_paused || sample.pause_requested {
            // The clock is not expected to move, so a stall can only be timed from when it is.
            self.progress_at = Some(now);
        }

        if sample.state == "playing" && sample.position > 0.5 {
            self.played = true;
        }

        let detected = if sample.listener_paused || sample.pause_requested || finished {
            // The listener's own pause, or a song that played through, is never an interruption.
            self.unrequested_pause_since = None;
            None
        } else if sample.state == "playing" {
            self.unrequested_pause_since = None;
            let still_since = self.progress_at.unwrap_or(now);
            (now.duration_since(still_since) >= STALL_AFTER)
                .then_some(PlaybackInterruption::Stalled)
        } else if sample.is_advertisement || !self.played {
            // A paused advertisement is AdPlaybackRecovery's to resume, and a page that has not
            // started yet is still loading; neither is the page stopping on its own.
            self.unrequested_pause_since = None;
            None
        } else {
            let since = *self.unrequested_pause_since.get_or_insert(now);
            (now.duration_since(since) >= UNREQUESTED_PAUSE_AFTER)
                .then_some(PlaybackInterruption::StoppedByPage)
        };

        match (self.current, detected) {
            (None, Some(kind)) => {
                self.current = Some(kind);
                WatchChange::Interrupted(kind)
            }
            // A stall the page then gives up on is still the same interruption to the listener.
            (Some(_), Some(_)) => WatchChange::Unchanged,
            // Only a clock moving while playing is a recovery. A page that empties itself jumps its
            // position back to zero, and that jump is the interruption getting worse.
            (Some(_), None)
                if (moved && sample.state == "playing") || sample.listener_paused || finished =>
            {
                self.current = None;
                WatchChange::Recovered
            }
            _ => WatchChange::Unchanged,
        }
    }
}

/// How long a seek in place has to bring a stalled song back before the song is loaded again.
pub const RESEEK_GRACE: Duration = Duration::from_secs(8);

/// How many stalls in one song are answered by seeking in place. A song that stalls more often
/// than this is loaded again instead.
pub const MAX_RESEEKS: u8 = 2;

/// Below this many seconds a reloaded song simply starts again rather than seeking back.
pub const RESUME_FLOOR: f64 = 2.0;

/// What a shell does about a song that stalled, decided by [`StallRecovery::step`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StallStep {
    /// Nothing to do now.
    Wait,
    /// Seek to where the song stalled. The page's player then asks for that part of the stream
    /// again, which is usually all a stalled stream needs.
    Reseek { position: f64 },
    /// Load the same song again and, once it plays, seek back to `position` if it is past
    /// [`RESUME_FLOOR`]. A fresh load gets the page a fresh stream.
    Reload { position: f64 },
    /// Recovery did not bring the song back: say so with [`PlaybackInterruption::message`] and
    /// stop showing it as loading.
    GiveUp,
}

/// Brings a stalled song back before telling the listener it stopped.
///
/// The official page sometimes stops getting its stream partway through a song: its clock stands
/// still while it says it is playing, and [`PlaybackWatch`] calls that a stall. Choosing the song
/// again nearly always fixes it, so Goosic does that itself, in two steps: a seek in place, then,
/// if the clock still has not moved after [`RESEEK_GRACE`], one fresh load that resumes where the
/// song stopped. Only when both have failed is the listener told.
///
/// It lasts for one song, across its reload: [`StallRecovery::reset`] it when another song is
/// chosen, never for the reload it asked for. An advertisement is never seeked or reloaded.
#[derive(Debug, Default, Clone, Copy)]
pub struct StallRecovery {
    reseeks: u8,
    reloaded: bool,
    reseeked_at: Option<Instant>,
    gave_up: bool,
}

impl StallRecovery {
    /// Forgets everything, for a newly chosen song.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The old stall is over: the song moved, or the listener chose another position in it.
    /// A seek must not renew the automatic reseeks and reload already spent on the same song.
    pub fn clear_stall(&mut self) {
        self.reseeked_at = None;
        self.gave_up = false;
    }

    /// Whether recovery has given up on this song, so its stall is the listener's to see.
    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    /// Whether the song is stalled and Goosic is still trying to bring it back, so it shows as
    /// loading and not yet as stopped.
    pub fn recovering(&self) -> bool {
        self.reseeked_at.is_some()
    }

    /// The page reports nothing any more, as [`PlaybackWatch::silent`] found. A seek means nothing
    /// to it, so only the one fresh load is left. An advertisement is only said to have stopped.
    pub fn page_died(&mut self, is_advertisement: bool, position: f64) -> StallStep {
        self.reseeked_at = None;
        if is_advertisement || self.reloaded {
            self.gave_up = true;
            return StallStep::GiveUp;
        }
        self.reloaded = true;
        StallStep::Reload { position }
    }

    /// Called with every believed sample: `stalled` is whether [`PlaybackWatch::interruption`] is
    /// a [`PlaybackInterruption::Stalled`], and `position` is where the song stands.
    pub fn step(
        &mut self,
        stalled: bool,
        is_advertisement: bool,
        position: f64,
        now: Instant,
    ) -> StallStep {
        if !stalled {
            self.clear_stall();
            return StallStep::Wait;
        }
        if is_advertisement || self.gave_up {
            return StallStep::Wait;
        }
        let position = if position.is_finite() {
            position.max(0.0)
        } else {
            0.0
        };
        match self.reseeked_at {
            None if self.reseeks < MAX_RESEEKS => {
                self.reseeks += 1;
                self.reseeked_at = Some(now);
                StallStep::Reseek { position }
            }
            Some(at) if now.saturating_duration_since(at) < RESEEK_GRACE => StallStep::Wait,
            _ => {
                self.reseeked_at = None;
                if self.reloaded {
                    self.gave_up = true;
                    StallStep::GiveUp
                } else {
                    self.reloaded = true;
                    StallStep::Reload { position }
                }
            }
        }
    }
}

/// Where a reloaded song seeks back to once it plays, or `None` to let it start over.
pub fn resume_position(position: f64) -> Option<f64> {
    (position.is_finite() && position > RESUME_FLOOR).then_some(position)
}

/// How far a song that was to go on from [`SongPlace`] may play from its start before that is taken
/// for where it is. The page seeks as soon as it plays, so by then no seek is coming.
const RETURNS_WITHIN_SECONDS: f64 = 10.0;

/// Where the song is, kept when the page stops, so that Play goes on from there.
///
/// Only a song's own clock counts. A page that emptied its player reports 0, an advertisement has a
/// clock of its own, and a song loaded again plays from its start for a moment before it seeks.
#[derive(Debug, Default, Clone, Copy)]
pub struct SongPlace {
    position: f64,
    /// The song has been loaded again and has not been seen back at `position` yet.
    returning: bool,
    /// An advertisement was playing, and the page has not gone on to the song since.
    in_advertisement: bool,
}

impl SongPlace {
    /// Forgets the place: another song was chosen, or this one ended.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The listener or a recovery moves the song.
    pub fn move_to(&mut self, position: f64) {
        *self = Self {
            position,
            ..Self::default()
        };
    }

    /// Whether there is a place to go back to.
    pub fn is_kept(&self) -> bool {
        !self.in_advertisement && resume_position(self.position).is_some()
    }

    /// The place to go back to, when there is one.
    pub fn kept(&self) -> Option<f64> {
        self.is_kept().then_some(self.position)
    }

    /// The song is being loaded again: where it starts. That is its beginning if an advertisement
    /// was cut short, because going on from the song's place could pass over it.
    pub fn load(&mut self) -> f64 {
        if self.in_advertisement {
            self.reset();
        }
        self.returning = self.is_kept();
        resume_position(self.position).unwrap_or(0.0)
    }

    /// Where a seek in place belongs, for a page that says it is at `position`. One that has not
    /// gone back yet stands near the start, and a seek there would take the place of its own.
    pub fn seek_from(&self, position: f64) -> f64 {
        if self.returning {
            self.position
        } else {
            position
        }
    }

    /// While a manual seek settles, keep the requested place but still track ad handoff.
    pub fn observe_while_seeking(&mut self, state: &str, is_advertisement: bool) {
        // Only the page going on by itself ends one: an emptied page no longer names it.
        self.in_advertisement = is_advertisement || (self.in_advertisement && state != "playing");
    }

    /// Takes in one believed sample.
    pub fn observe(&mut self, state: &str, position: f64, buffering: bool, is_advertisement: bool) {
        self.observe_while_seeking(state, is_advertisement);
        if is_advertisement || !has_started(state, position, buffering, false) {
            return;
        }
        let away = position < self.position - SEEK_LANDED_TOLERANCE_SECONDS;
        if !(self.returning && away && position < RETURNS_WITHIN_SECONDS) {
            self.move_to(position);
        }
    }
}

/// A position in `0..count` that differs from call to call. Not cryptographic, and it does not
/// need to be: it picks the next shuffled track.
pub fn random_index(count: usize) -> usize {
    use std::hash::{BuildHasher, Hasher};
    if count == 0 {
        return 0;
    }
    // Each `RandomState` is keyed afresh, so hashing nothing still yields a new value per call.
    let value = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    (value % count as u64) as usize
}

/// `seconds` as `m:ss`, or `h:mm:ss` past an hour. Nonsense renders as `0:00`.
pub fn time_text(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_owned();
    }
    let total = seconds.floor() as u64;
    let (hours, minutes, secs) = (total / 3_600, (total % 3_600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

/// Whether the scrubber may move at all. Zero-length media would make an empty range, and
/// advertisements are never seekable.
pub fn is_seekable(duration: f64, owner: Owner, is_advertisement: bool) -> bool {
    duration > 0.0 && owner != Owner::None && !is_advertisement
}

/// The position a seek request should actually ask for, or `None` when the request is not
/// meaningful.
///
/// The Swift shell clamped with `min(max(…))`, which passes a NaN straight through to the player.
/// This refuses it instead, and refuses a seek into media with no known length.
pub fn clamp_seek(position: f64, duration: f64) -> Option<f64> {
    if !position.is_finite() || !duration.is_finite() || duration <= 0.0 {
        return None;
    }
    Some(position.clamp(0.0, duration))
}

/// The volume a request should actually set, or `None` when the request is not a number.
pub fn clamp_volume(volume: f64) -> Option<f64> {
    volume.is_finite().then(|| volume.clamp(0.0, 1.0))
}

/// The gain, 0 to 1, a volume slider at `position` (0 to 1) plays at.
///
/// Loudness is heard logarithmically, so a slider that moved the gain in a straight line spent
/// almost all of its travel between "loud" and "louder". Cubing the position is the usual
/// approximation of an audio-taper potentiometer -- half way is about -18 dB and a tenth of the
/// way about -60 dB -- and unlike a pure decibel curve it still reaches true silence at zero. The
/// player and the saved preference hold the gain; only the slider and its percentage work in
/// positions, so a saved volume opens at the same slider position on every platform.
pub fn volume_gain(position: f64) -> f64 {
    let position = if position.is_finite() {
        position.clamp(0.0, 1.0)
    } else {
        0.0
    };
    position * position * position
}

/// The slider position, 0 to 1, that plays at `gain`; the inverse of [`volume_gain`].
pub fn volume_position(gain: f64) -> f64 {
    if gain.is_finite() {
        gain.clamp(0.0, 1.0).cbrt()
    } else {
        0.0
    }
}

/// A seek the shell has asked for and not yet seen the player confirm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendingSeek {
    pub position: f64,
    pub requested_at: Instant,
}

impl PendingSeek {
    /// Whether a confirmed position means this seek is over — it landed, or it has had long
    /// enough that the player's own report is the truth again.
    pub fn is_settled_by(&self, confirmed_time: f64, now: Instant) -> bool {
        let elapsed = now
            .saturating_duration_since(self.requested_at)
            .as_secs_f64();
        settle_seek(confirmed_time, self.position, elapsed).settled
    }
}

/// What the position line shows while a seek is on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeekShown {
    /// The position to draw.
    pub shown: f64,
    /// Whether the pending seek is finished with and can be forgotten.
    pub settled: bool,
}

/// Where the position line sits for a seek to `target` asked for `elapsed_seconds` ago, when the
/// player now reports `confirmed`.
///
/// The player keeps reporting the old position for a moment after a seek, and drawing it made the
/// thumb jump back before jumping forward. The target is shown until a report lands near it or
/// the settle window has passed; a clock that cannot be read counts as the window having passed,
/// so a broken timer never pins the thumb in place. This is the clock-free form both shells call,
/// with the elapsed time measured on their own clocks.
pub fn settle_seek(confirmed: f64, target: f64, elapsed_seconds: f64) -> SeekShown {
    let landed = (confirmed - target).abs() < SEEK_LANDED_TOLERANCE_SECONDS;
    let waited = !elapsed_seconds.is_finite()
        || elapsed_seconds < 0.0
        || elapsed_seconds >= SEEK_SETTLE_WINDOW.as_secs_f64();
    if landed || waited || !target.is_finite() {
        SeekShown {
            shown: confirmed,
            settled: true,
        }
    } else {
        SeekShown {
            shown: target,
            settled: false,
        }
    }
}

/// Where the scrubber should sit: the pending seek while it is still settling, otherwise the
/// position the player last confirmed.
pub fn displayed_position(current_time: f64, pending: Option<PendingSeek>, now: Instant) -> f64 {
    match pending {
        Some(seek) if now.saturating_duration_since(seek.requested_at) < SEEK_SETTLE_WINDOW => {
            seek.position
        }
        _ => current_time,
    }
}

/// What a renderer reported, reduced to the parts the shell checks before believing it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReportedSample<'a> {
    pub generation: u64,
    pub video_id: &'a str,
    pub current_time: f64,
    pub duration: f64,
}

/// Whether the shell should act on a sample from `host`.
///
/// This is deliberately the cheaper of two layers. The web host has already applied the full
/// [`crate::bridge::rejection_reason`] — bridge version, document token, sequence, volume range —
/// before forwarding anything, so this does not repeat it. It asks only what the shell itself
/// knows: that `host` holds the lease, at this generation, for the video it loaded, with a
/// position that is a real number. Deleting either layer would remove one that is doing work.
pub fn believes_sample(
    host: Owner,
    lease: &PlaybackState,
    loaded_video_id: Option<&str>,
    sample: &ReportedSample<'_>,
) -> bool {
    host != Owner::None
        && lease.owner == host
        && sample.generation == lease.generation
        && loaded_video_id == Some(sample.video_id)
        && sample.current_time.is_finite()
        && sample.current_time >= 0.0
        && sample.duration.is_finite()
        && sample.duration >= 0.0
}

/// How close to its length a stopped track has to be for the stop to count as its end.
pub const END_TOLERANCE_SECONDS: f64 = 1.5;

/// Whether a report says the track has played through.
///
/// A player normally says `ended`. With YouTube Music's Automix off -- see
/// [`crate::bridge::AUTOMIX_OFF_SCRIPT`] -- the official page instead stops a fraction of a second
/// short of the length and says `paused`, and a shell that waited for `ended` sat silent after
/// every song. A pause that close to the end is the end, unless the listener paused it.
pub fn has_finished(state: &str, position: f64, duration: f64, listener_paused: bool) -> bool {
    state == "ended"
        || (state == "paused"
            && !listener_paused
            && duration.is_finite()
            && duration > 0.0
            && position.is_finite()
            && position >= duration - END_TOLERANCE_SECONDS)
}

/// The song is playing somewhere short of its end, which only a replay produces once that end
/// has been acted on.
fn is_playing_before_the_end(state: &str, position: f64, duration: f64) -> bool {
    state == "playing"
        && duration.is_finite()
        && duration > 0.0
        && position.is_finite()
        && position < duration - END_TOLERANCE_SECONDS
}

/// A sample as [`should_advance_after_end`] needs to see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndSample<'a> {
    pub state: &'a str,
    pub is_advertisement: bool,
    pub video_id: &'a str,
    pub position: f64,
    pub duration: f64,
}

/// Whether a sample means the queue should move on.
///
/// Advertisements end too, and must never advance the queue; a player reports its end
/// repeatedly, so only the first report for a video counts; and a pause the listener asked for is
/// not an end even at the last second -- see [`has_finished`].
pub fn should_advance_after_end(
    sample: &EndSample<'_>,
    last_ended_video_id: Option<&str>,
    listener_paused: bool,
) -> bool {
    !sample.is_advertisement
        && last_ended_video_id != Some(sample.video_id)
        && has_finished(
            sample.state,
            sample.position,
            sample.duration,
            listener_paused,
        )
}

/// What to do with the volume a web player reports.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VolumeSync {
    /// Advertisements never touch the stored volume.
    Ignore,
    /// Kept for source compatibility with existing shells; a hidden official renderer never
    /// supplies a user volume choice, so `volume_sync` no longer returns this variant.
    Follow { volume: f64, muted: bool },
    /// The page differs from the chosen volume or mute state. Reapply that choice.
    PushStored,
    /// The page matches the chosen volume and mute state.
    AlreadyMatches,
}

/// Reconciles a hidden official page's volume with the user's.
///
/// Its renderer cannot receive a user's volume input. A different value, even after the first
/// preference push, means the page reset or replaced its media element. Keep the chosen value
/// authoritative so a background page cannot silently turn itself up to full volume.
pub fn volume_sync(
    _applied_for_load: bool,
    is_advertisement: bool,
    reported_volume: f64,
    reported_muted: bool,
    stored_volume: f64,
    stored_muted: bool,
) -> VolumeSync {
    if is_advertisement {
        VolumeSync::Ignore
    } else if (reported_volume - stored_volume).abs() > 0.01 || reported_muted != stored_muted {
        VolumeSync::PushStored
    } else {
        VolumeSync::AlreadyMatches
    }
}

/// Coalesces a preference change into one still waiting to be saved.
///
/// Every field is carried. The Swift shell's earlier version copied six of the eight fields it
/// had at the time and dropped
/// `shuffle` and `repeatMode`, so toggling shuffle within a second of a volume drag was never
/// saved. A newer value wins; a field the update does not set keeps the pending one.
pub fn merge_preferences(
    pending: Option<PreferencesPatch>,
    update: PreferencesPatch,
) -> PreferencesPatch {
    let Some(pending) = pending else {
        return update;
    };
    PreferencesPatch {
        theme: update.theme.or(pending.theme),
        volume: update.volume.or(pending.volume),
        muted: update.muted.or(pending.muted),
        autoplay: update.autoplay.or(pending.autoplay),
        last_route: update.last_route.or(pending.last_route),
        queue_visible: update.queue_visible.or(pending.queue_visible),
        shuffle: update.shuffle.or(pending.shuffle),
        repeat_mode: update.repeat_mode.or(pending.repeat_mode),
        artwork_background: update.artwork_background.or(pending.artwork_background),
        hide_explicit: update.hide_explicit.or(pending.hide_explicit),
        start_page: update.start_page.or(pending.start_page),
        reduce_motion: update.reduce_motion.or(pending.reduce_motion),
        update_channel: update.update_channel.or(pending.update_channel),
    }
}

/// What the now-playing bar shows under the title, including when there is nothing to say.
pub fn now_playing_subtitle(track: Option<&Track>) -> String {
    match track {
        None => "Choose a track to begin".to_owned(),
        Some(track) => {
            let text = track.secondary_text();
            if text.is_empty() {
                track.duration.clone()
            } else {
                text
            }
        }
    }
}

/// What one sample means for the queue.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EndVerdict {
    /// The track has played through, reported for the first time: move the queue on.
    pub advance: bool,
    /// An advertisement's handoff left content paused: ask the page to play, once.
    pub resume: bool,
}

/// When a play's natural end moves the queue, decided identically by every shell.
///
/// The Mac and Windows once kept different guards, and each had a hole the other did not. The
/// Mac counted any finish for a new video id, so a sample could end a play that had never been
/// heard; Windows required the play to be heard but never resumed content an advertisement left
/// paused. This holds all of it: an end counts only for the play being requested, only after it
/// has been heard playing, never during or straight after an advertisement, and only once. A
/// shell calls [`EndGuard::begin`] for every load, including a repeat of the same song.
#[derive(Debug, Default, Clone, Copy)]
pub struct EndGuard {
    /// The current play has been heard playing, so an end for it is real.
    pub heard: bool,
    /// The current play's end has been acted on already.
    pub handled: bool,
    pub ads: AdPlaybackRecovery,
}

impl EndGuard {
    /// Starts a new play.
    pub fn begin(&mut self) {
        *self = EndGuard::default();
    }

    /// Feeds one accepted sample. `is_current` says the sample describes the requested play; an
    /// advertisement inside that play counts as current.
    pub fn observe(
        &mut self,
        is_current: bool,
        advertisement: bool,
        state: &str,
        position: f64,
        duration: f64,
        listener_paused: bool,
    ) -> EndVerdict {
        if !is_current {
            return EndVerdict::default();
        }
        let resume = self.ads.observe(advertisement, state, listener_paused);
        if self.handled && !advertisement && is_playing_before_the_end(state, position, duration) {
            // Heard again after its end was acted on: a replay from Previous, a seek back, or
            // Play after the queue stopped. Its next end is a new one, and must not be swallowed.
            self.handled = false;
        }
        if !advertisement && state == "playing" && !self.handled {
            self.heard = true;
        }
        let advance = !advertisement
            && !self.handled
            && self.heard
            && !self.ads.awaiting_content
            && has_finished(state, position, duration, listener_paused);
        if advance {
            self.handled = true;
            self.heard = false;
        }
        EndVerdict { advance, resume }
    }

    /// An unsettled seek may still report the old position or an old terminal state. Keep
    /// tracking advertisement handoffs, but leave the current play's end bookkeeping untouched.
    pub fn observe_while_seeking(
        &mut self,
        advertisement: bool,
        state: &str,
        listener_paused: bool,
    ) -> EndVerdict {
        EndVerdict {
            advance: false,
            resume: self.ads.observe(advertisement, state, listener_paused),
        }
    }

    /// The page moved past the requested play on its own after it was heard. Answers whether this
    /// is the first end recorded for it, so the queue advances once.
    pub fn page_ended(&mut self, is_current: bool) -> bool {
        if !is_current || self.handled {
            return false;
        }
        self.handled = true;
        self.heard = false;
        true
    }
}

/// What to do about a requested track that has not been heard playing yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum StartWatchAction {
    /// Keep waiting; the page may still be loading.
    Wait = 0,
    /// Ask the page to play, once, as the listener's click already did.
    Nudge = 1,
    /// The page will not play it: say so and let the queue move on.
    GiveUp = 2,
    /// Nothing more to watch for.
    Done = 3,
}

/// How long a loaded page may sit silent before it is asked, once, to play.
pub const START_NUDGE_AFTER_SECONDS: f64 = 4.0;

/// How long a loaded page may go without playing before the track is given up on.
pub const START_GIVE_UP_AFTER_SECONDS: f64 = 20.0;

/// Decides how long a requested track may sit silent before the shell says it cannot be played.
///
/// The official page sometimes loads a track and never starts it: it swaps in another version
/// that stays at an empty media element, its `play()` is interrupted and nobody asks again, or it
/// stops behind something only the page can show. The page reports "paused" for all of those,
/// exactly as it does for a track the listener paused, so without a deadline the player sat on
/// a silent track and the click looked like it did nothing. A page that is merely slow reports
/// "playing" while it buffers. [`StartWatch`] counts none of that time and [`has_started`] says
/// when the watch is over; the SwiftUI and WinUI shells still end it at the first "playing".
///
/// `heard_playing` counts an advertisement: the page is working and the track follows it. A
/// listener who pressed Play or Pause since the load has taken over, and their choice is theirs
/// to end. A NaN or negative `since_loaded_seconds` waits.
pub fn start_watch(
    since_loaded_seconds: f64,
    heard_playing: bool,
    listener_took_over: bool,
    nudged: bool,
) -> StartWatchAction {
    if heard_playing || listener_took_over {
        return StartWatchAction::Done;
    }
    if since_loaded_seconds >= START_GIVE_UP_AFTER_SECONDS {
        return StartWatchAction::GiveUp;
    }
    if !nudged && since_loaded_seconds >= START_NUDGE_AFTER_SECONDS {
        return StartWatchAction::Nudge;
    }
    StartWatchAction::Wait
}

/// Whether a sample shows that the page has started, so nothing need ask it to play again.
///
/// `play()` makes an element report "playing" at once, before it has any data, and the page can
/// still swap the element's source, which leaves it paused at the start. So the song counts once
/// its clock has moved. An advertisement that plays counts as it is: the track follows it.
pub fn has_started(state: &str, position: f64, buffering: bool, is_advertisement: bool) -> bool {
    state == "playing" && (is_advertisement || (!buffering && position > 0.0))
}

/// How long to wait for a page that has not reported anything. It has not arrived, so there is no
/// song yet to call refused; the personal reader gives YouTube Music as long to answer.
pub const NO_REPORT_GIVE_UP_AFTER_SECONDS: f64 = 45.0;

/// How often one load is asked to play. Each ask that brings out a moment of "playing" earns a new
/// deadline, so without a limit the asking could go on for ever.
pub const START_ASKS: u8 = 3;

/// The most that one step of a watch counts as silence. Steps come every second, so a longer gap
/// is the computer asleep: Windows' clock goes on meanwhile, and the page does not.
const LONGEST_STEP_SECONDS: f64 = 2.0;

/// How many songs in a row may be given up on, with nothing heard in between, before Goosic stays
/// on the last. By then the songs are not the likely cause, and the next would fail the same way.
pub const REFUSALS_IN_A_ROW: u8 = 3;

/// What to do about a song that was asked for and has not started; see [`StartWatch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartStep {
    /// Keep waiting; the page may still be loading.
    Wait,
    /// Ask the page to play.
    Nudge,
    /// Nothing more to watch for.
    Done,
    /// The page will not play this song: say so and let the queue move on.
    Skip,
    /// Stop waiting, but keep the song and its place, and say why.
    Keep(StartProblem),
}

/// Why a song that never started is kept rather than skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartProblem {
    /// The page never reported anything, which is the connection's doing and not the song's.
    NoPage,
    /// An advertisement has not started. Moving on would be going round it.
    Advertisement,
    /// The page will not play the song, nor the ones before it.
    WouldNotPlay,
}

impl StartProblem {
    /// What the listener is told in the player bar.
    pub fn message(self) -> &'static str {
        match self {
            Self::NoPage => "The player couldn’t load. Check your connection and try again.",
            Self::Advertisement => PlaybackInterruption::Stalled.message(true),
            Self::WouldNotPlay => "The official player would not play this song",
        }
    }
}

/// Watches a requested song until it starts, and decides what becomes of one that does not.
///
/// [`start_watch`] times the page's silence. Three things are this one's to know. A page that has
/// not reported has not arrived, so its deadline is longer and counts from the first report once
/// there is one. Time the page spends saying it is playing is not silence, however long it
/// buffers: a page that does it for good has stalled, which is [`PlaybackWatch`]'s to answer. And
/// an ask that brings the page to say so has done something, so the next silence has its own ask
/// and its own deadline, [`START_ASKS`] times at most.
///
/// Feed it every believed sample with [`StartWatch::observe`], and call [`StartWatch::begin`] for
/// each wait. One lasts for the whole session, because it counts the songs given up on in a row.
#[derive(Debug, Default, Clone, Copy)]
pub struct StartWatch {
    /// Whether the last report of this wait was of an advertisement; `None` before the first.
    advertisement: Option<bool>,
    /// The page has said it is playing since the last step.
    says_playing: bool,
    stepped_at: f64,
    /// Seconds of silence since the wait began, the page first reported, or an ask was answered.
    silent: f64,
    nudged: bool,
    asks: u8,
    refusals: u8,
}

impl StartWatch {
    /// A wait begins: a song was chosen, loaded again, or asked for again after a pause.
    pub fn begin(&mut self) {
        *self = Self {
            refusals: self.refusals,
            ..Self::default()
        };
    }

    /// Takes in one sample, and answers whether it shows that the page [`has_started`].
    pub fn observe(
        &mut self,
        state: &str,
        position: f64,
        buffering: bool,
        is_advertisement: bool,
    ) -> bool {
        if self.advertisement.replace(is_advertisement).is_none() {
            self.fresh_silence();
        }
        self.says_playing |= state == "playing";
        let started = has_started(state, position, buffering, is_advertisement);
        if started {
            self.refusals = 0;
        }
        started
    }

    /// Called about once a second, with the seconds since the wait began.
    pub fn step(&mut self, waited: f64, started: bool, listener_took_over: bool) -> StartStep {
        let passed = waited - std::mem::replace(&mut self.stepped_at, waited);
        let passed = passed.min(LONGEST_STEP_SECONDS);
        if std::mem::take(&mut self.says_playing) && !started && !listener_took_over {
            if self.nudged && self.asks < START_ASKS {
                self.fresh_silence();
            }
            return StartStep::Wait;
        }
        self.silent += passed;
        match start_watch(self.silent, started, listener_took_over, self.nudged) {
            StartWatchAction::Wait => StartStep::Wait,
            StartWatchAction::Done => StartStep::Done,
            StartWatchAction::Nudge => {
                self.nudged = true;
                self.asks += 1;
                StartStep::Nudge
            }
            StartWatchAction::GiveUp => self.give_up(),
        }
    }

    fn give_up(&mut self) -> StartStep {
        match self.advertisement {
            None if self.silent < NO_REPORT_GIVE_UP_AFTER_SECONDS => StartStep::Wait,
            None => StartStep::Keep(StartProblem::NoPage),
            Some(true) => StartStep::Keep(StartProblem::Advertisement),
            Some(false) => self.refused_track(),
        }
    }

    /// A content track explicitly refused by the page counts just like a timed-out start.
    /// Only the first two consecutive refusals may advance; a real start clears this count.
    /// The refusal must describe the current load, never an advertisement or a stale load.
    pub fn refused_track(&mut self) -> StartStep {
        self.refusals = self.refusals.saturating_add(1);
        if self.refusals < REFUSALS_IN_A_ROW {
            StartStep::Skip
        } else {
            StartStep::Keep(StartProblem::WouldNotPlay)
        }
    }

    fn fresh_silence(&mut self) {
        self.silent = 0.0;
        self.nudged = false;
    }
}

/// Whether the player shows that it is loading instead of a Play or Pause it cannot honour yet.
///
/// Loading is the wait between a request and sound: a requested track not yet heard playing
/// (`awaiting_start`, which the start watch always ends), or a playing track the page reports as
/// buffering. A pause the listener asked for always shows as
/// paused, so the indicator never stands in for their choice, and it can never outlive the
/// watch: the specification forbids a permanent preparation spinner.
pub fn shows_loading(awaiting_start: bool, buffering: bool, listener_paused: bool) -> bool {
    !listener_paused && (awaiting_start || buffering)
}

/// How long after the computer wakes a Play from outside Goosic's own window is turned down
/// while [`SleepHold`] holds. Bluetooth headphones reconnect during this time and many send Play
/// when they do; macOS and Windows hand that to whichever app last played.
pub const WAKE_PLAY_GRACE_SECONDS: f64 = 15.0;

/// The shortest gap, in seconds, between two pauses [`SleepHold`] asks for. The page reports
/// twice a second, and a pause already on its way needs no second one.
pub const WAKE_REPAUSE_GAP_SECONDS: f64 = 1.0;

/// Keeps a song that was paused for sleep paused after the computer wakes, until the listener
/// plays it.
///
/// Pausing as the computer goes to sleep was not enough on its own. The pause is a request the
/// renderer handles later, and sleep does not wait for it, so the engine could still resume the
/// song when the machine woke; and headphones reconnecting on wake send Play through the system's
/// media controls, which reached the model as if the listener had pressed it. So a shell tells
/// this when the computer sleeps and wakes, and asks it about two things: whether a sample that
/// says the song is playing must be paused again, and whether a Play from the system's media
/// controls is honoured. The listener's own Play in Goosic, or choosing a song, ends the hold at
/// once. Times are seconds on any clock of the shell's that only moves forward.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct SleepHold {
    /// A song was loaded when the computer slept and nobody has played it since.
    pub held: bool,
    /// The computer has woken since it slept. Until it has, no outside Play is honoured: the
    /// machine is still asleep, or in one of Power Nap's dark wakes with nobody at it.
    pub woke: bool,
    /// When it woke.
    pub woke_at: f64,
    /// When the last pause was asked for, so one is not asked for on every sample.
    pub repaused_at: Option<f64>,
}

impl SleepHold {
    /// The computer is going to sleep. `has_track` says a song is loaded, playing or not: one the
    /// listener had already paused is held too, so headphones waking up cannot start it.
    pub fn sleeping(&mut self, has_track: bool) {
        self.held = self.held || has_track;
        self.woke = false;
        self.repaused_at = None;
    }

    /// The computer woke, with someone at it.
    pub fn woke(&mut self, now: f64) {
        if self.held {
            self.woke = true;
            self.woke_at = now;
        }
    }

    /// The listener played through Goosic itself, or chose a song: the hold ends.
    pub fn release(&mut self) {
        *self = SleepHold::default();
    }

    /// A confirmed sample of the current song. Answers whether the renderer started it on its own
    /// and it must be paused again; an advertisement is paused the same way, never skipped.
    pub fn should_repause(&mut self, state: &str, now: f64) -> bool {
        if !self.held || state != "playing" {
            return false;
        }
        if let Some(at) = self.repaused_at {
            if now >= at && now - at < WAKE_REPAUSE_GAP_SECONDS {
                return false;
            }
        }
        self.repaused_at = Some(now);
        true
    }

    /// A Play from the system's media controls, a headset or another device. Answers whether to
    /// honour it. Once the grace after waking has passed it is the listener's, and ends the hold.
    pub fn allows_system_play(&mut self, now: f64) -> bool {
        if !self.held {
            return true;
        }
        // A clock that is not a number never passes the grace.
        let grace_passed = (now - self.woke_at)
            .partial_cmp(&WAKE_PLAY_GRACE_SECONDS)
            .is_some_and(|order| order.is_ge());
        if !self.woke || !grace_passed {
            return false;
        }
        self.release();
        true
    }
}

#[cfg(test)]
mod sleep_hold_tests {
    use super::{SleepHold, WAKE_PLAY_GRACE_SECONDS};

    fn slept_and_woke(has_track: bool) -> SleepHold {
        let mut hold = SleepHold::default();
        hold.sleeping(has_track);
        hold.woke(100.0);
        hold
    }

    #[test]
    fn nothing_is_held_without_a_sleep() {
        let mut hold = SleepHold::default();
        assert!(!hold.should_repause("playing", 1.0));
        assert!(hold.allows_system_play(1.0));
    }

    #[test]
    fn nothing_is_held_when_no_song_was_loaded() {
        let mut hold = slept_and_woke(false);
        assert!(!hold.should_repause("playing", 101.0));
        assert!(hold.allows_system_play(101.0));
    }

    #[test]
    fn a_song_that_starts_by_itself_after_waking_is_paused_again() {
        let mut hold = slept_and_woke(true);
        assert!(hold.should_repause("playing", 100.5));
        assert!(!hold.should_repause("paused", 100.6));
    }

    #[test]
    fn a_pause_is_asked_for_at_most_once_a_second() {
        let mut hold = slept_and_woke(true);
        assert!(hold.should_repause("playing", 100.0));
        assert!(!hold.should_repause("playing", 100.5));
        assert!(hold.should_repause("playing", 101.0));
    }

    #[test]
    fn it_keeps_pausing_a_renderer_that_starts_hours_later() {
        let mut hold = SleepHold::default();
        hold.sleeping(true);
        // A dark wake: no wake with someone at the machine, and the engine resumes anyway.
        assert!(hold.should_repause("playing", 5000.0));
        hold.woke(9000.0);
        assert!(hold.should_repause("playing", 9000.2));
    }

    #[test]
    fn a_play_from_headphones_reconnecting_on_wake_is_turned_down() {
        let mut hold = slept_and_woke(true);
        assert!(!hold.allows_system_play(100.0));
        assert!(!hold.allows_system_play(100.0 + WAKE_PLAY_GRACE_SECONDS - 0.1));
        assert!(hold.held, "turning one down keeps the hold");
    }

    #[test]
    fn no_outside_play_is_honoured_before_the_computer_wakes() {
        let mut hold = SleepHold::default();
        hold.sleeping(true);
        assert!(!hold.allows_system_play(10_000.0));
        assert!(!hold.allows_system_play(f64::NAN));
    }

    #[test]
    fn a_media_key_after_the_grace_plays_and_ends_the_hold() {
        let mut hold = slept_and_woke(true);
        assert!(hold.allows_system_play(100.0 + WAKE_PLAY_GRACE_SECONDS));
        assert!(!hold.held);
        assert!(!hold.should_repause("playing", 200.0));
    }

    #[test]
    fn the_listeners_own_play_ends_the_hold_at_once() {
        let mut hold = slept_and_woke(true);
        hold.release();
        assert!(!hold.should_repause("playing", 100.5));
        assert!(hold.allows_system_play(100.5));
    }

    #[test]
    fn sleeping_again_keeps_a_hold_that_was_never_released() {
        let mut hold = slept_and_woke(true);
        hold.sleeping(false);
        assert!(hold.held);
        assert!(!hold.woke, "a play needs the next wake");
        assert!(!hold.allows_system_play(1_000.0));
    }
}

#[cfg(test)]
mod start_watch_tests {
    use super::{
        start_watch, StartProblem, StartStep, StartWatch, StartWatchAction::*, START_ASKS,
    };

    // The same cases the Windows shell's copy was held to before it moved here.

    #[test]
    fn a_page_that_just_loaded_is_given_time() {
        assert_eq!(start_watch(1.0, false, false, false), Wait);
        assert_eq!(start_watch(f64::NAN, false, false, false), Wait);
    }

    #[test]
    fn a_page_still_silent_after_a_few_seconds_is_asked_to_play_once() {
        assert_eq!(start_watch(4.0, false, false, false), Nudge);
        assert_eq!(start_watch(6.0, false, false, true), Wait);
    }

    #[test]
    fn a_track_that_never_plays_is_given_up_on() {
        assert_eq!(start_watch(20.0, false, false, true), GiveUp);
        assert_eq!(start_watch(45.0, false, false, false), GiveUp);
    }

    #[test]
    fn a_track_that_has_played_is_never_given_up_on() {
        assert_eq!(start_watch(60.0, true, false, false), Done);
    }

    #[test]
    fn a_pause_the_listener_chose_is_left_alone() {
        assert_eq!(start_watch(5.0, false, true, false), Done);
        assert_eq!(start_watch(60.0, false, true, false), Done);
    }

    #[test]
    fn a_song_has_started_once_its_clock_moves() {
        use super::has_started;
        assert!(has_started("playing", 0.4, false, false));
        assert!(!has_started("playing", 0.0, false, false), "only said so");
        assert!(!has_started("playing", 0.0, true, false), "no data yet");
        assert!(!has_started("playing", 90.0, true, false), "seeking back");
        assert!(!has_started("paused", 0.4, false, false));
        assert!(has_started("playing", 0.0, true, true), "an advertisement");
        assert!(!has_started("paused", 0.0, false, true));
    }

    /// What the watch decides second by second, for a page that reports `state` at 0:00 in each,
    /// or nothing.
    fn watch(
        watch: &mut StartWatch,
        says: impl IntoIterator<Item = Option<&'static str>>,
    ) -> Vec<(usize, StartStep)> {
        watch.begin();
        let mut acts = Vec::new();
        for (second, state) in says.into_iter().enumerate() {
            if let Some(state) = state {
                watch.observe(state, 0.0, false, false);
            }
            match watch.step(second as f64, false, false) {
                StartStep::Wait => {}
                act => acts.push((second, act)),
            }
            if !matches!(acts.last(), None | Some((_, StartStep::Nudge))) {
                break;
            }
        }
        acts
    }

    /// A page that says it is playing in some seconds and is paused in the others.
    fn flips(seconds: usize, plays: impl Fn(usize) -> bool) -> Vec<(usize, StartStep)> {
        let says =
            (0..seconds).map(|second| Some(if plays(second) { "playing" } else { "paused" }));
        watch(&mut StartWatch::default(), says)
    }

    #[test]
    fn a_page_that_stays_paused_is_asked_once_and_then_given_up_on() {
        let acts = flips(60, |_| false);
        assert_eq!(acts, [(4, StartStep::Nudge), (20, StartStep::Skip)]);
    }

    #[test]
    fn a_page_that_never_reports_is_the_connection_and_not_the_song() {
        let mut start = StartWatch::default();
        let gone = (45, StartStep::Keep(StartProblem::NoPage));
        // However many songs it happens to: none of them was refused.
        for _ in 0..4 {
            assert_eq!(watch(&mut start, [None; 60]), [(4, StartStep::Nudge), gone]);
        }
        let refused = watch(&mut start, [Some("paused"); 60]);
        assert_eq!(refused.last(), Some(&(20, StartStep::Skip)));
    }

    #[test]
    fn the_deadline_counts_from_the_first_report_of_a_late_page() {
        let says = (0..90).map(|second| (second >= 30).then_some("paused"));
        let acts = watch(&mut StartWatch::default(), says);
        let (nudge, skip) = (StartStep::Nudge, StartStep::Skip);
        assert_eq!(acts, [(4, nudge), (33, nudge), (49, skip)]);
    }

    /// The ask made before the page was there counts like the others.
    #[test]
    fn a_late_page_is_asked_no_more_often_than_another() {
        let says = (0..200).map(|second| match second {
            0..30 => None,
            _ if second % 6 == 5 => Some("playing"),
            _ => Some("paused"),
        });
        let acts = watch(&mut StartWatch::default(), says);
        assert!(
            matches!(acts.last(), Some((_, StartStep::Skip))),
            "{acts:?}"
        );
        let asks = acts.iter().filter(|(_, act)| *act == StartStep::Nudge);
        assert_eq!(asks.count(), usize::from(START_ASKS), "{acts:?}");
    }

    /// On Windows the clock goes on while the computer sleeps, and the page does not.
    #[test]
    fn the_hours_a_computer_sleeps_are_not_the_page_s_silence() {
        for (reported, waits_until) in [(true, 20), (false, 45)] {
            let mut start = StartWatch::default();
            start.begin();
            if reported {
                start.observe("paused", 0.0, false, false);
            }
            let slept = |second: u32| f64::from(second) + if second > 10 { 28_800.0 } else { 0.0 };
            let ended = (0..60).find(|second| {
                let step = start.step(slept(*second), false, false);
                !matches!(step, StartStep::Wait | StartStep::Nudge)
            });
            let ended = ended.expect("an end");
            assert!((waits_until - 2..=waits_until).contains(&ended), "{ended}");
        }
    }

    #[test]
    fn a_pause_after_buffering_has_its_own_ask_and_deadline() {
        // Paused for 6 s, buffering for 60 s, then paused from second 66.
        let acts = flips(100, |second| (6..66).contains(&second));
        let (nudge, skip) = (StartStep::Nudge, StartStep::Skip);
        assert_eq!(acts, [(4, nudge), (69, nudge), (85, skip)]);
    }

    /// Earlier silence must not take away the ask a new pause is promised.
    #[test]
    fn a_pause_after_much_earlier_silence_is_still_asked() {
        // Two silences of 19 s, each ended by the page saying it plays, then a third.
        let acts = flips(70, |second| matches!(second, 19 | 20 | 40 | 41));
        let last = acts.iter().find(|(second, _)| *second > 41);
        assert!(matches!(last, Some((_, StartStep::Nudge))), "{acts:?}");
    }

    #[test]
    fn a_page_that_only_ever_says_it_is_playing_is_given_up_on() {
        // A moment of "playing" after every ask, or so often that none is due in between.
        for every in [2, 3, 6, 19] {
            let acts = flips(200, |second| second % every == every - 1);
            assert!(
                matches!(acts.last(), Some((_, StartStep::Skip))),
                "{acts:?}"
            );
            let asks = acts.iter().filter(|(_, act)| *act == StartStep::Nudge);
            assert!(asks.count() <= usize::from(START_ASKS), "{acts:?}");
        }
    }

    #[test]
    fn an_advertisement_that_does_not_start_is_never_skipped() {
        // What twenty seconds without another report come to.
        let silence = |watch: &mut StartWatch| {
            let steps = (0..=20).map(|second| watch.step(f64::from(second), false, false));
            steps.last().unwrap()
        };
        let mut watch = StartWatch::default();
        for _ in 0..4 {
            watch.begin();
            watch.observe("paused", 0.0, false, true);
            let kept = StartStep::Keep(StartProblem::Advertisement);
            assert_eq!(silence(&mut watch), kept);
        }
        // The song after it is a song like any other.
        watch.begin();
        watch.observe("paused", 0.0, false, true);
        watch.observe("paused", 0.0, false, false);
        assert_eq!(silence(&mut watch), StartStep::Skip);
    }

    #[test]
    fn songs_are_not_skipped_for_ever_when_none_starts() {
        let mut start = StartWatch::default();
        let ends = |start: &mut StartWatch| watch(start, [Some("paused"); 60]).pop().unwrap().1;
        let kept = StartStep::Keep(StartProblem::WouldNotPlay);
        assert_eq!(ends(&mut start), StartStep::Skip);
        assert_eq!(ends(&mut start), StartStep::Skip);
        assert_eq!(ends(&mut start), kept);
        assert_eq!(ends(&mut start), kept, "until something starts");
        assert!(start.observe("playing", 0.5, false, false));
        assert_eq!(ends(&mut start), StartStep::Skip);
    }

    #[test]
    fn an_explicit_page_refusal_counts_with_start_timeouts() {
        let mut start = StartWatch::default();
        assert_eq!(start.refused_track(), StartStep::Skip);
        let timeout = watch(&mut start, [Some("paused"); 60]).pop().unwrap().1;
        assert_eq!(timeout, StartStep::Skip);
        start.begin();
        assert_eq!(
            start.refused_track(),
            StartStep::Keep(StartProblem::WouldNotPlay)
        );
        assert!(start.observe("playing", 0.5, false, false));
        start.begin();
        assert_eq!(start.refused_track(), StartStep::Skip);
    }

    #[test]
    fn the_watch_ends_with_a_start_or_with_the_listener() {
        let mut watch = StartWatch::default();
        assert!(!watch.observe("playing", 0.0, false, false));
        assert_eq!(watch.step(0.0, false, false), StartStep::Wait);
        assert!(watch.observe("playing", 0.5, false, false));
        assert_eq!(watch.step(1.0, true, false), StartStep::Done);
        watch.observe("playing", 0.0, false, false);
        assert_eq!(watch.step(60.0, false, true), StartStep::Done);
    }

    #[test]
    fn loading_shows_while_waiting_for_sound_but_never_over_a_pause() {
        use super::shows_loading;
        assert!(
            shows_loading(true, false, false),
            "a requested track not yet heard"
        );
        assert!(
            shows_loading(false, true, false),
            "a playing track that is buffering"
        );
        assert!(!shows_loading(false, false, false), "playing");
        assert!(!shows_loading(true, true, true), "the listener paused");
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_replay_after_the_end_arms_a_new_end() {
        let mut guard = EndGuard::default();
        guard.begin();
        guard.observe(true, false, "playing", 10.0, 200.0, false);
        assert!(
            guard
                .observe(true, false, "ended", 200.0, 200.0, false)
                .advance
        );
        assert!(
            !guard
                .observe(true, false, "ended", 200.0, 200.0, false)
                .advance,
            "the same end reported again"
        );
        assert!(
            !guard
                .observe(true, false, "playing", 199.5, 200.0, false)
                .advance,
            "a last sample at the end is not a replay"
        );
        assert!(
            !guard
                .observe(true, false, "ended", 200.0, 200.0, false)
                .advance
        );
        guard.observe(true, false, "playing", 0.5, 200.0, false);
        assert!(
            guard
                .observe(true, false, "ended", 200.0, 200.0, false)
                .advance,
            "heard again from the start, so it ends again"
        );
        assert!(!guard.page_ended(true), "and only once");
    }

    #[test]
    fn an_end_counts_once_and_only_after_the_play_was_heard() {
        let mut guard = EndGuard::default();
        guard.begin();
        assert!(
            !guard
                .observe(true, false, "ended", 0.0, 200.0, false)
                .advance,
            "a play never heard cannot end"
        );
        guard.observe(true, false, "playing", 10.0, 200.0, false);
        assert!(
            !guard
                .observe(false, false, "ended", 200.0, 200.0, false)
                .advance
        );
        assert!(
            guard
                .observe(true, false, "paused", 199.5, 200.0, false)
                .advance
        );
        assert!(
            !guard
                .observe(true, false, "ended", 200.0, 200.0, false)
                .advance
        );
        assert!(!guard.page_ended(true), "already handled");
        guard.begin();
        guard.observe(true, false, "playing", 1.0, 200.0, false);
        assert!(
            guard.page_ended(true),
            "a repeat of the same song is a new play"
        );
    }

    #[test]
    fn an_advertisement_neither_ends_the_play_nor_leaves_it_paused() {
        let mut guard = EndGuard::default();
        guard.observe(true, false, "playing", 1.0, 200.0, false);
        let during = guard.observe(true, true, "ended", 30.0, 30.0, false);
        assert_eq!(during, EndVerdict::default());
        let after = guard.observe(true, false, "paused", 200.0, 200.0, false);
        assert!(
            after.resume && !after.advance,
            "content left paused is resumed, not ended"
        );
        assert!(
            !guard
                .observe(true, false, "paused", 200.0, 200.0, true)
                .resume
        );
        guard.observe(true, false, "playing", 199.0, 200.0, false);
        assert!(
            guard
                .observe(true, false, "ended", 200.0, 200.0, false)
                .advance
        );
    }

    #[test]
    fn stale_end_samples_do_not_consume_the_play_while_seeking_back() {
        for state in ["paused", "ended"] {
            let mut guard = EndGuard::default();
            guard.observe(true, false, "playing", 198.0, 200.0, false);
            let requested_at = Instant::now();
            let seek = PendingSeek {
                position: 30.0,
                requested_at,
            };
            assert!(!seek.is_settled_by(199.5, requested_at + Duration::from_millis(100)));
            assert!(!guard.observe_while_seeking(false, state, false).advance);
            assert!(guard.heard && !guard.handled);

            assert!(seek.is_settled_by(30.0, requested_at + Duration::from_millis(200)));
            guard.observe(true, false, "playing", 30.0, 200.0, false);
            assert!(
                guard
                    .observe(true, false, "ended", 200.0, 200.0, false)
                    .advance
            );
            assert!(
                !guard
                    .observe(true, false, "ended", 200.0, 200.0, false)
                    .advance
            );
        }
    }

    #[test]
    fn a_seek_does_not_suppress_the_advertisement_handoff() {
        let mut guard = EndGuard::default();
        guard.observe(true, false, "playing", 198.0, 200.0, false);
        let ad = guard.observe_while_seeking(true, "ended", false);
        assert_eq!(ad, EndVerdict::default());
        let after = guard.observe_while_seeking(false, "paused", false);
        assert!(after.resume && !after.advance);
        assert!(guard.heard && !guard.handled);
        assert!(!guard.observe_while_seeking(false, "paused", false).resume);
    }

    #[test]
    fn a_listener_pause_near_the_end_is_not_the_end() {
        let mut guard = EndGuard::default();
        guard.observe(true, false, "playing", 198.0, 200.0, false);
        assert!(
            !guard
                .observe(true, false, "paused", 199.5, 200.0, true)
                .advance
        );
    }

    use super::*;

    #[test]
    fn a_stall_is_seeked_first_then_reloaded_then_given_up() {
        let mut recovery = StallRecovery::default();
        let t0 = Instant::now();
        assert_eq!(
            recovery.step(true, false, 52.0, t0),
            StallStep::Reseek { position: 52.0 }
        );
        assert!(recovery.recovering());
        assert_eq!(
            recovery.step(true, false, 52.0, t0 + Duration::from_secs(5)),
            StallStep::Wait,
            "the seek is given its grace"
        );
        assert_eq!(
            recovery.step(true, false, 52.0, t0 + RESEEK_GRACE),
            StallStep::Reload { position: 52.0 }
        );
        // The reloaded song stalls again: one more seek, then the listener is told.
        let t1 = t0 + Duration::from_secs(40);
        assert_eq!(
            recovery.step(true, false, 53.0, t1),
            StallStep::Reseek { position: 53.0 }
        );
        assert_eq!(
            recovery.step(true, false, 53.0, t1 + RESEEK_GRACE),
            StallStep::GiveUp
        );
        assert!(recovery.gave_up());
        assert_eq!(
            recovery.step(true, false, 53.0, t1 + Duration::from_secs(30)),
            StallStep::Wait,
            "it gives up once"
        );
    }

    #[test]
    fn a_seek_that_works_ends_the_recovery() {
        let mut recovery = StallRecovery::default();
        let t0 = Instant::now();
        recovery.step(true, false, 30.0, t0);
        assert_eq!(
            recovery.step(false, false, 31.0, t0 + Duration::from_secs(2)),
            StallStep::Wait
        );
        assert!(!recovery.recovering());
        // A second stall later in the song gets its own seek.
        assert_eq!(
            recovery.step(true, false, 90.0, t0 + Duration::from_secs(60)),
            StallStep::Reseek { position: 90.0 }
        );
    }

    #[test]
    fn a_song_that_keeps_stalling_is_reloaded_after_its_seeks_run_out() {
        let mut recovery = StallRecovery::default();
        let t0 = Instant::now();
        for (i, at) in [10u64, 60].into_iter().enumerate() {
            let now = t0 + Duration::from_secs(at);
            assert_eq!(
                recovery.step(true, false, at as f64, now),
                StallStep::Reseek {
                    position: at as f64
                },
                "seek {i}"
            );
            recovery.step(false, false, at as f64 + 1.0, now + Duration::from_secs(1));
        }
        assert_eq!(
            recovery.step(true, false, 120.0, t0 + Duration::from_secs(120)),
            StallStep::Reload { position: 120.0 }
        );
    }

    #[test]
    fn an_advertisement_is_never_seeked_or_reloaded() {
        let mut recovery = StallRecovery::default();
        let t0 = Instant::now();
        assert_eq!(recovery.step(true, true, 5.0, t0), StallStep::Wait);
        assert_eq!(
            recovery.step(true, true, 5.0, t0 + Duration::from_secs(60)),
            StallStep::Wait
        );
        assert!(!recovery.recovering());
    }

    #[test]
    fn a_page_that_reports_nothing_is_dead_after_fifteen_seconds() {
        let mut watch = PlaybackWatch::default();
        for _ in 0..3 {
            assert!((0..14).all(|_| !watch.silent(1.0)));
            // Any report will do.
            watch.reported();
        }
        assert!((0..14).all(|_| !watch.silent(1.0)));
        assert!(watch.silent(1.0));
        assert_eq!(watch.interruption(), Some(PlaybackInterruption::Stalled));
        // It was only slow: its clock moving again ends that like any stall.
        let back = watch.observe(&watch_sample("playing", 31.0), Instant::now());
        assert_eq!(back, WatchChange::Recovered);
    }

    #[test]
    fn a_page_has_its_time_again_after_the_computer_slept() {
        let mut watch = PlaybackWatch::default();
        assert!((0..14).all(|_| !watch.silent(1.0)));
        assert!(!watch.silent(28_800.0));
        assert!((0..14).all(|_| !watch.silent(1.0)));
        assert!(watch.silent(1.0));
    }

    #[test]
    fn a_dead_page_is_loaded_again_once_and_an_advertisement_never() {
        let mut recovery = StallRecovery::default();
        let reload = StallStep::Reload { position: 30.0 };
        assert_eq!(recovery.page_died(false, 30.0), reload);
        // It played again and died again.
        recovery.step(false, false, 31.0, Instant::now());
        assert_eq!(recovery.page_died(false, 32.0), StallStep::GiveUp);
        assert!(recovery.gave_up() && !recovery.recovering());
        recovery.reset();
        assert_eq!(recovery.page_died(true, 5.0), StallStep::GiveUp);
        assert_eq!(recovery.page_died(false, 30.0), reload);
    }

    #[test]
    fn a_new_song_starts_its_recovery_over() {
        let mut recovery = StallRecovery::default();
        let t0 = Instant::now();
        recovery.step(true, false, 5.0, t0);
        recovery.step(true, false, 5.0, t0 + RESEEK_GRACE);
        recovery.reset();
        assert_eq!(
            recovery.step(true, false, 5.0, t0 + Duration::from_secs(30)),
            StallStep::Reseek { position: 5.0 }
        );
    }

    #[test]
    fn an_unknown_position_reseeks_from_the_start_and_a_short_one_is_not_resumed() {
        let mut recovery = StallRecovery::default();
        assert_eq!(
            recovery.step(true, false, f64::NAN, Instant::now()),
            StallStep::Reseek { position: 0.0 }
        );
        assert_eq!(resume_position(1.5), None);
        assert_eq!(resume_position(f64::NAN), None);
        assert_eq!(resume_position(52.0), Some(52.0));
    }

    fn watch_sample(state: &str, position: f64) -> WatchSample<'_> {
        WatchSample {
            state,
            position,
            duration: 226.0,
            is_advertisement: false,
            listener_paused: false,
            pause_requested: false,
        }
    }

    /// Feeds `sample` every half second from `from` for `seconds`, as the bridge reports, and
    /// returns every change that was not `Unchanged`.
    fn feed(
        watch: &mut PlaybackWatch,
        sample: WatchSample,
        from: Instant,
        seconds: f64,
        advancing: bool,
    ) -> Vec<WatchChange> {
        let mut changes = Vec::new();
        let steps = (seconds * 2.0) as u32;
        for step in 0..=steps {
            let elapsed = f64::from(step) * 0.5;
            let mut current = sample;
            if advancing {
                current.position += elapsed;
            }
            let change = watch.observe(&current, from + Duration::from_secs_f64(elapsed));
            if change != WatchChange::Unchanged {
                changes.push(change);
            }
        }
        changes
    }

    #[test]
    fn steady_playback_is_never_an_interruption() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        assert!(feed(&mut watch, watch_sample("playing", 0.0), t0, 120.0, true).is_empty());
        assert_eq!(watch.interruption(), None);
    }

    #[test]
    fn a_clock_standing_still_while_playing_is_a_stall_reported_once() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        feed(&mut watch, watch_sample("playing", 0.0), t0, 40.0, true);
        let t1 = t0 + Duration::from_secs(40);
        let short = feed(&mut watch, watch_sample("playing", 40.0), t1, 11.0, false);
        assert!(
            short.is_empty(),
            "ordinary buffering is not a stall: {short:?}"
        );
        let changes = feed(&mut watch, watch_sample("playing", 40.0), t1, 30.0, false);
        assert_eq!(
            changes,
            vec![WatchChange::Interrupted(PlaybackInterruption::Stalled)]
        );
        assert_eq!(watch.interruption(), Some(PlaybackInterruption::Stalled));
    }

    #[test]
    fn a_stall_ends_when_the_clock_moves_again() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        feed(&mut watch, watch_sample("playing", 40.0), t0, 13.0, false);
        assert_eq!(watch.interruption(), Some(PlaybackInterruption::Stalled));
        let t1 = t0 + Duration::from_secs(14);
        let changes = feed(&mut watch, watch_sample("playing", 40.0), t1, 5.0, true);
        assert_eq!(changes, vec![WatchChange::Recovered]);
        assert_eq!(watch.interruption(), None);
    }

    #[test]
    fn a_page_that_empties_itself_after_a_stall_stays_one_interruption() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        feed(&mut watch, watch_sample("playing", 37.0), t0, 13.0, false);
        let mut emptied = watch_sample("paused", 0.0);
        emptied.duration = 0.0;
        let t1 = t0 + Duration::from_secs(14);
        let changes = feed(&mut watch, emptied, t1, 60.0, false);
        assert!(
            changes.is_empty(),
            "no recovery and no second report: {changes:?}"
        );
        assert_eq!(watch.interruption(), Some(PlaybackInterruption::Stalled));
    }

    #[test]
    fn a_pause_nobody_asked_for_is_the_page_stopping_on_its_own() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        feed(&mut watch, watch_sample("playing", 0.0), t0, 30.0, true);
        let t1 = t0 + Duration::from_secs(31);
        let mut emptied = watch_sample("paused", 0.0);
        emptied.duration = 0.0;
        let early = feed(&mut watch, emptied, t1, 4.0, false);
        assert!(
            early.is_empty(),
            "a brief unrequested pause is not reported: {early:?}"
        );
        let changes = feed(&mut watch, emptied, t1, 10.0, false);
        assert_eq!(
            changes,
            vec![WatchChange::Interrupted(
                PlaybackInterruption::StoppedByPage
            )]
        );
    }

    #[test]
    fn a_fresh_page_that_loads_paused_and_is_nudged_is_not_reported() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        let mut announced = watch_sample("playing", 0.0);
        announced.duration = 0.0;
        assert_eq!(watch.observe(&announced, t0), WatchChange::Unchanged);
        let mut loading = watch_sample("paused", 0.0);
        loading.duration = 0.0;
        let slow = feed(&mut watch, loading, t0, 20.0, false);
        assert!(
            slow.is_empty(),
            "a slow load is not the page stopping: {slow:?}"
        );
        let t1 = t0 + Duration::from_secs(20);
        assert!(feed(&mut watch, watch_sample("playing", 0.0), t1, 60.0, true).is_empty());
    }

    #[test]
    fn the_listeners_own_pause_is_never_an_interruption_and_ends_one() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        let mut paused = watch_sample("paused", 80.0);
        paused.listener_paused = true;
        assert!(feed(&mut watch, paused, t0, 120.0, false).is_empty());

        let mut requested = watch_sample("playing", 80.0);
        requested.pause_requested = true;
        let t1 = t0 + Duration::from_secs(121);
        assert!(feed(&mut watch, requested, t1, 30.0, false).is_empty());

        let t2 = t1 + Duration::from_secs_f64(30.5);
        let resumed = feed(&mut watch, watch_sample("playing", 80.0), t2, 11.0, false);
        assert!(
            resumed.is_empty(),
            "the stall clock starts at the resume: {resumed:?}"
        );
        let t3 = t2 + Duration::from_secs(11);
        feed(&mut watch, watch_sample("playing", 80.0), t3, 2.0, false);
        assert_eq!(watch.interruption(), Some(PlaybackInterruption::Stalled));
        let t4 = t3 + Duration::from_secs(3);
        assert_eq!(watch.observe(&paused, t4), WatchChange::Recovered);
    }

    #[test]
    fn a_song_that_played_through_is_not_an_interruption() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        feed(&mut watch, watch_sample("playing", 200.0), t0, 25.5, true);
        let t1 = t0 + Duration::from_secs(26);
        assert!(feed(&mut watch, watch_sample("paused", 225.6), t1, 30.0, false).is_empty());
        let t2 = t1 + Duration::from_secs(31);
        assert!(feed(&mut watch, watch_sample("ended", 226.0), t2, 30.0, false).is_empty());
    }

    #[test]
    fn a_paused_advertisement_is_left_to_ad_recovery_but_a_stalled_one_is_reported() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        let mut ad = watch_sample("paused", 5.0);
        ad.is_advertisement = true;
        assert!(feed(&mut watch, ad, t0, 30.0, false).is_empty());
        ad.state = "playing";
        let t1 = t0 + Duration::from_secs(31);
        let changes = feed(&mut watch, ad, t1, 13.0, false);
        assert_eq!(
            changes,
            vec![WatchChange::Interrupted(PlaybackInterruption::Stalled)]
        );
        let message = PlaybackInterruption::Stalled.message(true);
        assert!(message.contains("ad stalled"), "{message}");
    }

    #[test]
    fn reset_forgets_an_interruption_for_the_next_load() {
        let mut watch = PlaybackWatch::default();
        let t0 = Instant::now();
        feed(&mut watch, watch_sample("playing", 40.0), t0, 13.0, false);
        assert!(watch.interruption().is_some());
        watch.reset();
        assert_eq!(watch.interruption(), None);
        let t1 = t0 + Duration::from_secs(14);
        assert!(feed(&mut watch, watch_sample("playing", 0.0), t1, 5.0, true).is_empty());
    }

    #[test]
    fn a_place_is_kept_through_what_is_not_the_song() {
        let mut place = SongPlace::default();
        assert!(!place.is_kept());
        place.observe("playing", 90.0, false, false);
        // Emptied, paused, an advertisement's clock, and a new source with no data yet.
        place.observe("paused", 0.0, false, false);
        place.observe("playing", 5.0, false, true);
        place.observe("playing", 0.0, true, false);
        assert_eq!(place.load(), 90.0);
        // The reloaded page plays from the start until it seeks, and may stop before that.
        place.observe("playing", 0.6, false, false);
        assert_eq!(place.load(), 90.0);
        assert_eq!(place.seek_from(0.6), 90.0);
        place.observe("playing", 89.0, false, false);
        assert_eq!(place.seek_from(89.4), 89.4);
        // Back. From here the song's clock is believed, wherever it goes.
        place.observe("playing", 4.0, false, false);
        assert_eq!(place.load(), 4.0);
    }

    #[test]
    fn a_pending_seek_keeps_the_requested_place_until_its_position_is_confirmed() {
        let mut place = SongPlace::default();
        place.observe("playing", 198.0, false, false);
        place.move_to(30.0);
        place.observe_while_seeking("playing", false);
        // If the host vanishes before acknowledgement, keep the target requested by the listener.
        assert_eq!(place.load(), 30.0);
        place.observe("playing", 31.0, false, false);
        assert_eq!(place.load(), 31.0);
    }

    #[test]
    fn a_pending_seek_still_remembers_an_interrupted_advertisement() {
        let mut place = SongPlace::default();
        place.move_to(30.0);
        place.observe_while_seeking("playing", true);
        place.observe_while_seeking("paused", false);
        assert_eq!(place.load(), 0.0);
    }

    #[test]
    fn a_song_starts_over_after_an_advertisement_that_was_cut_short() {
        let mut place = SongPlace::default();
        place.observe("playing", 90.0, false, false);
        place.observe("playing", 5.0, false, true);
        // The page dropped its player, and reports no advertisement any more.
        place.observe("paused", 0.0, false, false);
        assert!(!place.is_kept());
        assert_eq!(place.load(), 0.0);
        // One that played through leaves the song where it was.
        place.observe("playing", 90.0, false, false);
        place.observe("playing", 5.0, false, true);
        place.observe("playing", 90.0, true, false);
        assert_eq!(place.load(), 90.0);
    }

    #[test]
    fn a_place_follows_a_song_that_never_went_back() {
        let mut place = SongPlace::default();
        place.move_to(90.0);
        place.load();
        place.observe("playing", 9.0, false, false);
        assert_eq!(place.load(), 90.0);
        place.observe("playing", 11.0, false, false);
        assert_eq!(place.load(), 11.0);
    }

    #[test]
    fn a_place_is_forgotten_with_its_song_and_a_short_one_is_not_kept() {
        let mut place = SongPlace::default();
        place.observe("playing", 1.5, false, false);
        assert!(!place.is_kept());
        assert_eq!(place.load(), 0.0);
        place.move_to(f64::NAN);
        assert_eq!(place.load(), 0.0);
        place.move_to(90.0);
        place.reset();
        assert_eq!(place.load(), 0.0);
    }

    #[test]
    fn a_pause_is_not_called_a_stop() {
        let stopped = PlaybackInterruption::StoppedByPage;
        let paused = stopped.message_for(false, 200.0);
        assert!(paused.contains("paused") && paused.chars().count() <= 40);
        assert_eq!(stopped.message_for(false, 0.0), stopped.message(false));
        assert_eq!(stopped.message_for(true, 200.0), stopped.message(true));
        let stalled = PlaybackInterruption::Stalled;
        assert_eq!(stalled.message_for(false, 200.0), stalled.message(false));
    }

    #[test]
    fn interruption_messages_name_the_way_back_and_no_internals() {
        for kind in [
            PlaybackInterruption::Stalled,
            PlaybackInterruption::StoppedByPage,
        ] {
            for ad in [false, true] {
                let message = kind.message(ad);
                assert!(message.contains("again"), "{message}");
                assert!(
                    message.chars().count() <= 40,
                    "fits a status line: {message}"
                );
                assert!(!message.to_lowercase().contains("ump"), "{message}");
                assert!(!message.contains("attestation"), "{message}");
            }
        }
    }

    fn next(
        index: usize,
        count: usize,
        repeat: RepeatMode,
        shuffle: bool,
        wrapping: bool,
    ) -> Option<usize> {
        index_after(index, count, repeat, shuffle, wrapping, |n| {
            n.saturating_sub(1)
        })
    }

    #[test]
    fn an_empty_queue_has_nowhere_to_go() {
        assert_eq!(next(0, 0, RepeatMode::Off, false, true), None);
    }

    #[test]
    fn in_order_playback_walks_forward() {
        assert_eq!(next(0, 3, RepeatMode::Off, false, false), Some(1));
        assert_eq!(next(1, 3, RepeatMode::Off, false, false), Some(2));
    }

    #[test]
    fn the_end_of_a_queue_stops_so_radio_can_take_over() {
        assert_eq!(next(2, 3, RepeatMode::Off, false, false), None);
    }

    #[test]
    fn pressing_next_at_the_end_wraps_even_with_repeat_off() {
        assert_eq!(next(2, 3, RepeatMode::Off, false, true), Some(0));
    }

    #[test]
    fn repeat_all_wraps_at_the_natural_end() {
        assert_eq!(next(2, 3, RepeatMode::All, false, false), Some(0));
    }

    #[test]
    fn repeat_one_stays_on_the_same_track() {
        assert_eq!(next(1, 3, RepeatMode::One, false, false), Some(1));
        assert_eq!(next(1, 3, RepeatMode::One, false, true), Some(2));
    }

    #[test]
    fn previous_does_not_invent_a_neighbour() {
        assert_eq!(index_before(0, 0, RepeatMode::Off), None);
        assert_eq!(index_before(3, 3, RepeatMode::All), None);
        assert_eq!(index_before(0, 3, RepeatMode::Off), Some(0));
        assert_eq!(index_before(0, 3, RepeatMode::One), Some(0));
        assert_eq!(index_before(0, 3, RepeatMode::All), Some(2));
        assert_eq!(index_before(2, 3, RepeatMode::Off), Some(1));
        assert_eq!(next(3, 3, RepeatMode::One, true, true), None);
    }

    #[test]
    fn ad_handoff_waits_for_content_and_resumes_only_once() {
        let mut recovery = AdPlaybackRecovery::default();
        assert!(!recovery.observe(true, "playing", false));
        assert!(!recovery.observe(true, "ended", false));
        assert!(!recovery.observe(false, "ended", false));
        assert!(recovery.awaiting_content);
        assert!(recovery.observe(false, "paused", false));
        assert!(!recovery.observe(false, "paused", false));
        assert!(!recovery.observe(false, "playing", false));
        assert!(!recovery.awaiting_content);
        assert!(!recovery.observe(false, "paused", false));
        assert!(!recovery.observe(true, "paused", true));
        assert!(!recovery.observe(false, "paused", true));
        assert!(recovery.awaiting_content);
    }

    #[test]
    fn shuffle_never_picks_the_track_it_is_already_on() {
        for draw in 0..3 {
            let chosen = index_after(2, 4, RepeatMode::Off, true, false, |_| draw);
            assert_ne!(chosen, Some(2), "draw {draw} landed on the current track");
            assert!(chosen.is_some_and(|index| index < 4));
        }
        for _ in 0..200 {
            assert_ne!(
                index_after(2, 4, RepeatMode::Off, true, false, random_index),
                Some(2)
            );
        }
    }

    #[test]
    fn shuffle_reaches_every_other_track() {
        let reached: std::collections::HashSet<usize> = (0..3)
            .filter_map(|draw| index_after(1, 4, RepeatMode::Off, true, false, |_| draw))
            .collect();
        assert_eq!(reached, [0, 2, 3].into_iter().collect());
    }

    #[test]
    fn shuffle_over_a_single_track_stops_at_the_end_rather_than_looping() {
        assert_eq!(next(0, 1, RepeatMode::Off, true, false), None);
        assert_eq!(next(0, 1, RepeatMode::Off, true, true), Some(0));
    }

    #[test]
    fn time_text_covers_minutes_and_hours() {
        assert_eq!(time_text(0.0), "0:00");
        assert_eq!(time_text(9.0), "0:09");
        assert_eq!(time_text(222.0), "3:42");
        assert_eq!(time_text(3_723.0), "1:02:03");
    }

    #[test]
    fn time_text_refuses_to_render_nonsense() {
        assert_eq!(time_text(-1.0), "0:00");
        assert_eq!(time_text(f64::NAN), "0:00");
        assert_eq!(time_text(f64::INFINITY), "0:00");
    }

    #[test]
    fn nothing_is_seekable_before_the_host_reports_a_duration() {
        assert!(!is_seekable(0.0, Owner::OfficialWebView, false));
        assert!(!is_seekable(200.0, Owner::None, false));
        assert!(
            !is_seekable(200.0, Owner::OfficialWebView, true),
            "advertisements never seek"
        );
        assert!(is_seekable(200.0, Owner::OfficialWebView, false));
    }

    #[test]
    fn requests_are_clamped_and_nonsense_is_refused() {
        assert_eq!(clamp_seek(-5.0, 100.0), Some(0.0));
        assert_eq!(clamp_seek(500.0, 100.0), Some(100.0));
        assert_eq!(clamp_seek(f64::NAN, 100.0), None);
        assert_eq!(clamp_seek(10.0, 0.0), None);
        assert_eq!(clamp_volume(1.5), Some(1.0));
        assert_eq!(clamp_volume(-0.1), Some(0.0));
        assert_eq!(clamp_volume(f64::NAN), None);
    }

    /// The same cases as `VolumeTaperTests.swift` and the Windows `SliderFollowsAnAudioTaper`.
    #[test]
    fn the_volume_slider_follows_an_audio_taper() {
        for (position, gain) in [(0.0, 0.0), (0.5, 0.125), (1.0, 1.0), (1.5, 1.0)] {
            assert!(
                (volume_gain(position) - gain).abs() < 1e-10,
                "gain at {position}"
            );
            assert!(
                (volume_position(gain) - position.clamp(0.0, 1.0)).abs() < 1e-10,
                "position for {gain}"
            );
        }
        assert_eq!(volume_gain(f64::NAN), 0.0);
        assert_eq!(volume_position(-0.5), 0.0);
    }

    #[test]
    fn a_seek_is_shown_until_the_player_lands_near_it_or_a_second_passes() {
        let held = settle_seek(30.0, 120.0, 0.3);
        assert_eq!(
            held,
            SeekShown {
                shown: 120.0,
                settled: false
            }
        );
        assert_eq!(
            settle_seek(119.5, 120.0, 0.4),
            SeekShown {
                shown: 119.5,
                settled: true
            }
        );
        assert!(settle_seek(30.0, 120.0, 1.0).settled, "the window ran out");
        assert!(settle_seek(30.0, 120.0, f64::NAN).settled);
        assert!(settle_seek(30.0, 120.0, -1.0).settled);
        assert!(settle_seek(30.0, f64::NAN, 0.1).settled);
    }

    #[test]
    fn a_pending_seek_shows_until_it_lands_or_the_window_passes() {
        let requested_at = Instant::now();
        let seek = PendingSeek {
            position: 90.0,
            requested_at,
        };
        assert_eq!(displayed_position(10.0, Some(seek), requested_at), 90.0);
        assert_eq!(
            displayed_position(10.0, Some(seek), requested_at + SEEK_SETTLE_WINDOW),
            10.0
        );
        assert_eq!(displayed_position(10.0, None, requested_at), 10.0);
        assert!(
            seek.is_settled_by(89.0, requested_at),
            "landed within tolerance"
        );
        assert!(
            !seek.is_settled_by(10.0, requested_at),
            "still on the old position"
        );
        assert!(seek.is_settled_by(10.0, requested_at + SEEK_SETTLE_WINDOW));
    }

    fn lease(owner: Owner, generation: u64) -> PlaybackState {
        PlaybackState {
            account_id: None,
            owner,
            generation,
            sample_sequence: 0,
        }
    }

    fn sample(generation: u64, video_id: &str, current_time: f64) -> ReportedSample<'_> {
        ReportedSample {
            generation,
            video_id,
            current_time,
            duration: 200.0,
        }
    }

    #[test]
    fn a_sample_is_believed_only_from_the_lease_holder_for_its_own_load() {
        let official = lease(Owner::OfficialWebView, 4);
        let host = Owner::OfficialWebView;
        assert!(believes_sample(
            host,
            &official,
            Some("v"),
            &sample(4, "v", 10.0)
        ));
        assert!(!believes_sample(
            Owner::None,
            &official,
            Some("v"),
            &sample(4, "v", 10.0)
        ));
        assert!(
            !believes_sample(host, &official, Some("v"), &sample(3, "v", 10.0)),
            "stale generation"
        );
        assert!(
            !believes_sample(host, &official, Some("w"), &sample(4, "v", 10.0)),
            "another load"
        );
        assert!(
            !believes_sample(host, &official, None, &sample(4, "v", 10.0)),
            "nothing loaded"
        );
        assert!(!believes_sample(
            host,
            &official,
            Some("v"),
            &sample(4, "v", f64::NAN)
        ));
        assert!(!believes_sample(
            host,
            &official,
            Some("v"),
            &sample(4, "v", -1.0)
        ));
        assert!(!believes_sample(
            Owner::None,
            &lease(Owner::None, 4),
            Some("v"),
            &sample(4, "v", 1.0)
        ));
    }

    #[test]
    fn only_the_first_real_end_advances_the_queue() {
        let end = |state, is_advertisement, position| EndSample {
            state,
            is_advertisement,
            video_id: "v",
            position,
            duration: 229.0,
        };
        assert!(should_advance_after_end(
            &end("ended", false, 10.0),
            None,
            false
        ));
        assert!(should_advance_after_end(
            &end("ended", false, 10.0),
            Some("u"),
            false
        ));
        assert!(
            !should_advance_after_end(&end("ended", false, 10.0), Some("v"), false),
            "reported twice"
        );
        assert!(
            !should_advance_after_end(&end("ended", true, 10.0), None, false),
            "an advertisement ended"
        );
        assert!(!should_advance_after_end(
            &end("paused", false, 10.0),
            None,
            false
        ));
        assert!(
            should_advance_after_end(&end("paused", false, 228.8), None, false),
            "the official page stops just short of the end with Automix off"
        );
        assert!(
            !should_advance_after_end(&end("paused", false, 228.8), None, true),
            "the listener paused at the last second"
        );
    }

    #[test]
    fn a_pause_at_the_last_moment_is_the_end() {
        assert!(has_finished("ended", 10.0, 229.0, false));
        assert!(has_finished("paused", 228.8, 229.0, false));
        assert!(!has_finished("paused", 228.8, 229.0, true));
        assert!(!has_finished("paused", 120.0, 229.0, false));
        assert!(!has_finished("paused", 0.0, 0.0, false));
        assert!(!has_finished("playing", 229.0, 229.0, false));
        assert!(!has_finished("paused", f64::NAN, 229.0, false));
    }

    #[test]
    fn a_hidden_page_reapplies_the_chosen_volume_after_any_reset() {
        assert_eq!(
            volume_sync(false, false, 1.0, false, 0.4, false),
            VolumeSync::PushStored
        );
        assert_eq!(
            volume_sync(false, false, 0.4, true, 0.4, false),
            VolumeSync::PushStored
        );
        assert_eq!(
            volume_sync(false, false, 0.405, false, 0.4, false),
            VolumeSync::AlreadyMatches
        );
        assert_eq!(
            volume_sync(true, false, 1.0, false, 0.4, false),
            VolumeSync::PushStored
        );
        assert_eq!(
            volume_sync(true, false, 0.4, true, 0.4, false),
            VolumeSync::PushStored
        );
        assert_eq!(
            volume_sync(true, false, 0.4, false, 0.4, false),
            VolumeSync::AlreadyMatches
        );
        assert_eq!(
            volume_sync(false, true, 1.0, false, 0.4, false),
            VolumeSync::Ignore
        );
    }

    /// The Swift shell's merge lost this change. It is the case this port exists to keep.
    #[test]
    fn a_shuffle_change_made_while_a_volume_save_is_pending_is_not_lost() {
        let pending = PreferencesPatch {
            volume: Some(0.25),
            ..Default::default()
        };
        let merged = merge_preferences(
            Some(pending),
            PreferencesPatch {
                shuffle: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(merged.volume, Some(0.25));
        assert_eq!(merged.shuffle, Some(true));
        let merged = merge_preferences(
            Some(merged),
            PreferencesPatch {
                repeat_mode: Some("all".into()),
                volume: Some(0.5),
                ..Default::default()
            },
        );
        assert_eq!(merged.shuffle, Some(true));
        assert_eq!(merged.repeat_mode.as_deref(), Some("all"));
        assert_eq!(merged.volume, Some(0.5), "the newer value wins");

        let merged = merge_preferences(
            Some(merged),
            PreferencesPatch {
                artwork_background: Some(false),
                ..Default::default()
            },
        );
        assert_eq!(merged.shuffle, Some(true));
        assert_eq!(merged.artwork_background, Some(false));
    }

    #[test]
    fn a_first_change_is_saved_as_it_is() {
        let update = PreferencesPatch {
            theme: Some("dark".into()),
            ..Default::default()
        };
        assert_eq!(merge_preferences(None, update.clone()), update);
    }

    #[test]
    fn the_now_playing_subtitle_falls_back_when_nothing_is_playing() {
        assert_eq!(now_playing_subtitle(None), "Choose a track to begin");
    }
}

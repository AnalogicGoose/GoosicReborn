//! Carries one song from a request to sound: claim the lease from Rust, give the web host the
//! granted generation, report every sample back, and show only what Rust acknowledged.
//!
//! It decides nothing. `goosic-core` says whether a claim or a sample stands; the web host says
//! what the official page is doing. A sample Rust refuses pauses the page, because sound outside
//! the lease is the one thing no shell may make.
//!
//! Which song plays is the queue's to say: `ShellState` orders it, the shell calls
//! [`Player::play`], and a song that ends or is refused goes back to `ShellState` for the next.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use futures::StreamExt;
use goosic_gpui::state::ShellState;
use goosic_protocol::{Owner, PlaybackState, RequestPayload};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::media::{CommandAvailability, MediaSnapshot, NowPlaying};
use goosic_shell_support::navigation::PlaybackTransition;
use goosic_shell_support::playback::{
    EndGuard, EndVerdict, PendingSeek, PlaybackInterruption, PlaybackWatch, SleepHold, SongPlace,
    StallRecovery, StallStep, StartProblem, StartStep, StartWatch, WatchChange, WatchSample,
};
use goosic_shell_support::{media, playback, player_text, ServiceClient};
use gpui::{Context, Entity, SharedString};

use goosic_gpui::web_host::protocol::{
    Code, Command, Engine, Event, MediaCommand, Moved, Outcome, Showing, Shown, State,
};
use goosic_gpui::web_host::{Heard, WebHost};

/// How long after the last change of volume it is stored: a drag is one change.
const VOLUME_SETTLES: Duration = Duration::from_millis(400);
/// How many times in a row a lost host is replaced before the shell gives up on it.
const RESTARTS: u8 = 3;
const RESTART_AFTER: Duration = Duration::from_secs(1);
/// How often the shell looks at the clock, and the gap that means the computer slept: neither
/// Windows nor Linux tells a window about it in one way both share. The Mac does (`mac.rs`).
#[cfg(not(target_os = "macos"))]
const HEARTBEAT: Duration = Duration::from_secs(5);
#[cfg(not(target_os = "macos"))]
const SLEPT: Duration = Duration::from_secs(20);

/// What the page last reported, once Rust has accepted it.
#[derive(Clone, Copy)]
pub struct Progress {
    /// The page's own word for it, which the shared rules read.
    state: &'static str,
    pub position: f64,
    pub duration: f64,
    pub advertisement: bool,
    pub buffering: bool,
}

impl Progress {
    #[cfg(test)]
    pub fn at(state: &'static str, position: f64) -> Self {
        Self {
            state,
            position,
            duration: 200.,
            advertisement: false,
            buffering: false,
        }
    }

    pub fn playing(&self) -> bool {
        self.state == "playing"
    }
}

/// Neither an unsolicited page completion nor a refusal is permission to change tracks while
/// the listener's pause (including a sleep hold) is still in effect.
fn automatic_movement_allowed(listener_paused: bool, hold: &SleepHold) -> bool {
    !listener_paused && !hold.held
}

fn observe_play_end(
    end: &mut EndGuard,
    progress: Progress,
    seeking: bool,
    listener_paused: bool,
    hold: &SleepHold,
) -> EndVerdict {
    let paused = !automatic_movement_allowed(listener_paused, hold);
    if seeking || paused {
        // Keep tracking advertisement handoffs, but don't consume an unsolicited/stale end.
        end.observe_while_seeking(progress.advertisement, progress.state, paused)
    } else {
        end.observe(
            true,
            progress.advertisement,
            progress.state,
            progress.position,
            progress.duration,
            false,
        )
    }
}

enum Update {
    Granted {
        request: u64,
        generation: u64,
    },
    Refused {
        request: u64,
    },
    Acknowledged {
        state: PlaybackState,
        progress: Progress,
    },
    SampleRefused {
        generation: u64,
    },
    /// Nothing plays and nobody holds the lease, for a change of account.
    Quiet(Option<u64>),
}

mod way_back;

pub struct Player {
    landing: Option<way_back::Landing>,
    client: Option<Arc<ServiceClient>>,
    host: Option<WebHost>,
    /// The host has been told which profile to open. A load sent before that is refused.
    profile_open: bool,
    state: Entity<ShellState>,
    updates: mpsc::UnboundedSender<Update>,
    /// Counts requests, so an answer to one the listener has replaced is dropped.
    request: u64,
    generation: Option<u64>,
    /// A lease is being given back and claimed.
    leasing: bool,
    /// The lease is only to be given back.
    quieting: bool,
    /// For a host that replaces a lost one.
    heard: mpsc::UnboundedSender<Heard>,
    restarts: u8,
    restart_pending: bool,
    quitting: bool,
    awaiting_start: bool,
    /// The page is being loaded again to bring back a song that stalled.
    reviving: bool,
    /// Counts the waits for a start, so that only the last one is watched.
    starts: u64,
    start: StartWatch,
    listener_paused: bool,
    /// Play was pressed on a song heard before, and it has not been heard since.
    asked: bool,
    /// The page's silence is being counted.
    listening: bool,
    /// The gain the listener asked for; the slider works in positions.
    gain: f64,
    muted: bool,
    volume_changes: u64,
    /// The stored volume has been taken up, or the listener chose one before it came.
    volume_known: bool,
    /// Where a seek is going, shown until the page's own clock agrees.
    seeking: Option<PendingSeek>,
    end: EndGuard,
    watch: PlaybackWatch,
    recovery: StallRecovery,
    /// Where the song is, for a Play after it stopped.
    place: SongPlace,
    hold: SleepHold,
    started: Instant,
    /// When the sleep timer pauses the music.
    sleep_at: Option<Instant>,
    sleep_timers: u64,
    /// The host's engine has the system's media controls to show the song in.
    presents: bool,
    /// What they were last told, for which lease, and when.
    presented: Option<(u64, Option<Shown>, Instant)>,
    pub song: Option<Track>,
    pub progress: Option<Progress>,
    /// Why nothing is playing, for the player bar to say.
    pub problem: Option<SharedString>,
    /// What a test's host was told. A test has no program to start, so this stands in for one.
    #[cfg(test)]
    sent: Option<Vec<Command>>,
    /// Unit tests that inject lease replies must not start a real service/deadline thread.
    #[cfg(test)]
    manual_lease: bool,
}

/// Whether the media controls, which count the seconds themselves, still show the truth.
fn still_shown(last: Option<&Shown>, now: Option<&Shown>, since: Duration) -> bool {
    let (Some(last), Some(now)) = (last, now) else {
        return last.is_none() && now.is_none();
    };
    // The other fields are compared by reference, without copying the previous metadata
    // on every position sample. Name all fields so new transmitted fields cannot be missed.
    let Shown {
        title,
        artist,
        album,
        artwork,
        state,
        position,
        duration,
        next,
        previous,
        seek,
    } = last;
    title == &now.title
        && artist == &now.artist
        && album == &now.album
        && artwork == &now.artwork
        && *state == now.state
        && *duration == now.duration
        && *next == now.next
        && *previous == now.previous
        && *seek == now.seek
        && media::position_still_shown(*position, *state == Showing::Playing, since, now.position)
}

impl Player {
    pub fn new(
        client: Option<Arc<ServiceClient>>,
        state: Entity<ShellState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (updates, mut update_rx) = mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            while let Some(update) = update_rx.next().await {
                if this
                    .update(cx, |player, cx| player.apply(update, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // Every change the screens hear of, the system hears of.
        cx.observe_self(|player, cx| player.present(cx)).detach();
        cx.observe(&state, |player, _, cx| player.present(cx))
            .detach();
        let (heard, mut heard_rx) = mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            while let Some(heard) = heard_rx.next().await {
                if this
                    .update(cx, |player, cx| player.hear(heard, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.on_app_quit(|player, _| {
            player.quitting = true;
            async {}
        })
        .detach();
        let host = WebHost::spawn(&crate::paths::web_host(), heard.clone()).ok();
        if host.is_none() {
            state.update(cx, |state, _| state.host_gone());
        }
        #[cfg(not(target_os = "macos"))]
        Self::watch_the_clock(cx);
        Self {
            problem: host
                .is_none()
                .then(|| "The playback host did not start".into()),
            client,
            host,
            profile_open: false,
            state,
            updates,
            request: 0,
            generation: None,
            landing: None,
            leasing: false,
            quieting: false,
            heard,
            restarts: 0,
            restart_pending: false,
            quitting: false,
            awaiting_start: false,
            reviving: false,
            starts: 0,
            start: StartWatch::default(),
            listener_paused: false,
            asked: false,
            listening: false,
            gain: 1.,
            muted: false,
            volume_changes: 0,
            volume_known: false,
            seeking: None,
            end: EndGuard::default(),
            watch: PlaybackWatch::default(),
            recovery: StallRecovery::default(),
            place: SongPlace::default(),
            hold: SleepHold::default(),
            started: Instant::now(),
            sleep_at: None,
            sleep_timers: 0,
            presents: false,
            presented: None,
            song: None,
            progress: None,
            #[cfg(test)]
            sent: None,
            #[cfg(test)]
            manual_lease: false,
        }
    }

    fn has_host(&self) -> bool {
        #[cfg(test)]
        if self.sent.is_some() {
            return true;
        }
        self.host.is_some()
    }

    /// An open sign-in window is not an account transition. But once an account change begins,
    /// the previous queue must not claim the lease while it is being handed back.
    fn account_transition_in_progress(&self, cx: &gpui::App) -> bool {
        self.quieting || self.state.read(cx).changing_account()
    }

    /// Plays a song from its beginning.
    pub fn play(&mut self, song: Track, cx: &mut Context<Self>) {
        if self.account_transition_in_progress(cx) {
            return;
        }
        self.note_leaving(cx);
        self.place.reset();
        self.claim(song, cx);
    }

    /// Asks Rust for the lease at the generation it reports. Nothing loads until it is granted.
    fn claim(&mut self, song: Track, cx: &mut Context<Self>) {
        if self.account_transition_in_progress(cx) {
            return;
        }
        self.landing = None;
        let client = self.client.clone();
        let has_service = client.is_some();
        #[cfg(test)]
        let has_service = has_service || self.manual_lease;
        if !has_service || !self.has_host() {
            self.stop("Playback is not available", cx);
            return;
        }
        // The old song stops now, not when the new one loads: if the claim is refused, nothing
        // else would ever stop it.
        if let Some(generation) = self.generation {
            self.send(Command::Pause { generation });
        }
        self.advertising(false, cx);
        self.seeking = None;
        self.end.begin();
        self.watch.reset();
        self.recovery.reset();
        self.hold.release();
        self.request += 1;
        self.song = Some(song);
        self.progress = None;
        self.problem = None;
        self.generation = None;
        self.listener_paused = false;
        self.asked = false;
        self.awaiting_start = true;
        self.reviving = self.place.is_kept();
        cx.notify();

        match client {
            Some(client) => self.take_lease(client),
            // The fixture answers with a real Update::Granted or Refused on GPUI's test
            // scheduler. Keep the normal pending-lease/watch state until that answer.
            #[cfg(test)]
            None if self.manual_lease => self.leasing = true,
            None => unreachable!("service availability was checked"),
        }
        self.watch_start(cx);
    }

    /// Gives back the lease the last song had, if any, and claims the next. One exchange runs at a
    /// time: two would each act on a generation the other had moved on. A song chosen meanwhile
    /// takes its own turn when the answer arrives.
    fn take_lease(&mut self, client: Arc<ServiceClient>) {
        if std::mem::replace(&mut self.leasing, true) {
            return;
        }
        let request = self.request;
        let quieting = self.quieting;
        let updates = self.updates.clone();
        let refuse = {
            let updates = updates.clone();
            move || {
                let _ = updates.unbounded_send(if quieting {
                    Update::Quiet(None)
                } else {
                    Update::Refused { request }
                });
            }
        };
        let claimer = client.clone();
        let claim = move |current: PlaybackState| {
            if quieting {
                let _ = updates.unbounded_send(Update::Quiet(Some(current.generation)));
                return;
            }
            let payload = RequestPayload {
                owner: Some(Owner::OfficialWebView),
                generation: Some(current.generation),
                ..Default::default()
            };
            claimer.send("playback.claim", payload, move |answer| {
                let update = match lease(answer.ok()) {
                    Some(state) if state.owner == Owner::OfficialWebView => Update::Granted {
                        request,
                        generation: state.generation,
                    },
                    _ => Update::Refused { request },
                };
                let _ = updates.unbounded_send(update);
            });
        };
        let releaser = client.clone();
        client.send("state.get", RequestPayload::default(), move |answer| {
            let Some(current) = lease(answer.ok()) else {
                return refuse();
            };
            if current.owner == Owner::None {
                return claim(current);
            }
            let payload = RequestPayload {
                owner: Some(current.owner),
                generation: Some(current.generation),
                ..Default::default()
            };
            releaser.send("playback.release", payload, move |answer| {
                match lease(answer.ok()) {
                    Some(free) => claim(free),
                    None => refuse(),
                }
            });
        });
    }

    /// Stops, gives the lease back, and tells `ShellState` when nothing holds it.
    pub fn quiet(&mut self, cx: &mut Context<Self>) {
        self.withdraw();
        if let Some(generation) = self.generation.take() {
            self.send(Command::Pause { generation });
        }
        self.request += 1;
        self.landing = None;
        self.song = None;
        self.place.reset();
        self.progress = None;
        self.problem = None;
        self.seeking = None;
        self.awaiting_start = false;
        self.advertising(false, cx);
        let Some(client) = self.client.clone() else {
            self.state.update(cx, |state, cx| {
                state.quieted(None);
                cx.notify();
            });
            return;
        };
        self.quieting = true;
        self.take_lease(client);
        cx.notify();
    }

    /// Carries out what `ShellState` asks of the host.
    pub fn tell(&mut self, command: Command) {
        let opens = matches!(command, Command::Open { .. });
        if matches!(command, Command::Close { .. }) {
            self.profile_open = false;
        }
        self.send(command);
        if opens {
            self.profile_open = true;
            self.load();
        }
    }

    /// A song the queue is on that has not been asked for, such as one put back at launch.
    pub fn show(&mut self, song: Option<&Track>, cx: &mut Context<Self>) {
        // The old queue remains in ShellState until the account change answers; do not present
        // it as a playable restored song after Quiet.
        let song = if self.account_transition_in_progress(cx) {
            None
        } else {
            song
        };
        if self.generation.is_none() && !self.awaiting_start && self.song.as_ref() != song {
            self.song = song.cloned();
            self.place.reset();
            self.progress = None;
            cx.notify();
        }
    }

    fn restart_host(&mut self, cx: &mut Context<Self>) {
        if self.quitting || self.restart_pending || self.host.is_some() {
            return;
        }
        if self.restarts >= RESTARTS {
            self.problem = Some("The playback host could not restart. Restart Goosic.".into());
            cx.notify();
            return;
        }
        self.restarts += 1;
        self.restart_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESTART_AFTER).await;
            let _ = this.update(cx, |player, cx| {
                player.restart_pending = false;
                if player.quitting || player.host.is_some() {
                    return;
                }
                match WebHost::spawn(&crate::paths::web_host(), player.heard.clone()) {
                    Ok(host) => {
                        player.host = Some(host);
                        player.state.update(cx, |state, cx| {
                            state.host_starting();
                            cx.notify();
                        });
                    }
                    Err(_) => {
                        // Creation failed before there was a pipe to report Heard::Gone.
                        // The state is still Gone: don't repeatedly clear its account/page work.
                        player.restart_host(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Music that would start by itself as the computer wakes is paused again.
    #[cfg(not(target_os = "macos"))]
    fn watch_the_clock(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut last = std::time::SystemTime::now();
            loop {
                cx.background_executor().timer(HEARTBEAT).await;
                let now = std::time::SystemTime::now();
                let gap = now.duration_since(last).unwrap_or_default();
                last = now;
                let alive = this.update(cx, |player, cx| {
                    if gap > SLEPT {
                        let now = player.now();
                        player.mark_sleep(cx);
                        player.hold.woke(now);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// A track can be chosen while its Rust lease is still in flight. Hold it as well: a late
    /// grant will load the official page under the existing pause latch, and any unsolicited
    /// playing sample after it loads is repaused by the normal sleep hold.
    fn mark_sleep(&mut self, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, _| state.cancel_pending_transport());
        let pending = self.generation.is_none() && self.awaiting_start && self.song.is_some();
        self.hold.sleeping(self.generation.is_some() || pending);
        if pending {
            self.listener_paused = true;
            self.asked = false;
            cx.notify();
        }
    }

    /// The computer is going to sleep. A song the listener had already paused is held too, so that
    /// nothing starts it on waking.
    #[cfg(target_os = "macos")]
    pub fn sleeping(&mut self, cx: &mut Context<Self>) {
        self.mark_sleep(cx);
        self.pause(cx);
    }

    #[cfg(target_os = "macos")]
    pub fn woke(&mut self) {
        self.hold.woke(self.now());
    }

    // ---- The system's media controls ------------------------------------------------------------

    /// Local presentation surfaces may use a sample only for the currently acknowledged
    /// lease and account. A quieting owner is already giving this session back.
    pub fn presentation_generation(&self, cx: &gpui::App) -> Option<u64> {
        let generation = self.generation?;
        let state = self.state.read(cx);
        let account = state
            .accounts
            .as_ref()
            .and_then(|a| a.active_account_id.as_deref());
        goosic_shell_support::on_air::accepted_sample(
            Some(generation),
            state.player.as_ref(),
            account,
            self.leasing || self.quieting,
        )
        .then_some(generation)
    }

    /// The Session separately checks the WebView profile scope.
    pub fn on_air_caption(&self, cx: &gpui::App) -> String {
        if self.presentation_generation(cx).is_none() {
            return String::new();
        }
        let Some(progress) = self.progress else {
            return String::new();
        };
        goosic_shell_support::on_air::caption(
            self.song.as_ref(),
            self.is_playing() && !self.is_loading(),
            progress.advertisement,
            progress.buffering,
        )
    }

    pub fn snapshot(&self, cx: &gpui::App) -> MediaSnapshot {
        let state = self.state.read(cx);
        MediaSnapshot {
            track: self.song.clone(),
            current_time: self.position(),
            duration: self.duration(),
            is_paused: !self.is_playing(),
            owner: match self.generation {
                Some(_) => Owner::OfficialWebView,
                None => Owner::None,
            },
            is_advertisement: self.progress.is_some_and(|progress| progress.advertisement),
            has_queue: state.queue_controls().len != 0,
            transition: if self.leasing {
                PlaybackTransition::Claiming
            } else {
                PlaybackTransition::Idle
            },
            volume: self.gain,
            is_muted: self.muted,
            is_ready: self.progress.is_some(),
        }
    }

    /// A new explicit playback request can retry failed presentation artwork, even
    /// when its album shares the old cover URL. Position samples never change this.
    pub fn artwork_request(&self) -> u64 {
        self.request
    }

    /// A sample Rust has accepted, for a test with no service or host behind the player.
    #[cfg(test)]
    pub fn accept(&mut self, sequence: u64, progress: Progress, cx: &mut Context<Self>) {
        self.accept_for_account(None, sequence, progress, cx);
    }

    #[cfg(test)]
    pub fn accept_for_account(
        &mut self,
        account_id: Option<String>,
        sequence: u64,
        progress: Progress,
        cx: &mut Context<Self>,
    ) {
        let state = PlaybackState {
            account_id,
            owner: Owner::OfficialWebView,
            generation: *self.generation.get_or_insert(1),
            sample_sequence: sequence,
        };
        self.apply(Update::Acknowledged { state, progress }, cx);
    }

    /// Tells the system's media controls what plays, when that has changed.
    fn present(&mut self, cx: &gpui::App) {
        let (Some(generation), true) = (self.generation, self.presents) else {
            return;
        };
        let snapshot = self.system_snapshot(cx, false);
        let (now, can) = (
            NowPlaying::from_snapshot(&snapshot),
            CommandAvailability::from_snapshot(&snapshot),
        );
        let playing = !snapshot.is_paused;
        let shown = now.is_active.then(|| Shown {
            title: now.title.unwrap_or_default(),
            artist: now.artist.unwrap_or_default(),
            album: now.album.unwrap_or_default(),
            artwork: now.artwork_url.filter(|url| url.starts_with("https://")),
            state: if playing {
                Showing::Playing
            } else {
                Showing::Paused
            },
            position: now.elapsed_time,
            duration: now.duration,
            next: can.next && !self.hold.held,
            previous: can.previous && !self.hold.held,
            seek: can.change_position && !self.hold.held,
        });
        if let Some((lease, last, at)) = &self.presented {
            if *lease == generation && still_shown(last.as_ref(), shown.as_ref(), at.elapsed()) {
                return;
            }
        }
        self.presented = Some((generation, shown.clone(), Instant::now()));
        self.send(Command::Present { generation, shown });
    }

    /// Takes the song out of the system's media controls while the host still knows the
    /// generation it was shown under. Once that is dropped, `present` can say nothing more, and
    /// the controls would go on showing a song that their buttons no longer reach.
    fn withdraw(&mut self) {
        let Some((generation, Some(_), _)) = &self.presented else {
            return;
        };
        let generation = *generation;
        self.presented = Some((generation, None, Instant::now()));
        self.send(Command::Present {
            generation,
            shown: None,
        });
    }

    /// The system can act only on the current acknowledged lease and an available profile.
    /// No native media command may reverse an in-flight listener or recovery intention.
    fn system_ready(&self, generation: u64, cx: &gpui::App, pause_during_seek: bool) -> bool {
        let state = self.state.read(cx);
        self.generation == Some(generation)
            && self.profile_open
            && !self.leasing
            && !self.quieting
            && !state.account_busy()
            && state.player.as_ref().is_some_and(|playback| {
                playback.generation == generation
                    && playback.owner == Owner::OfficialWebView
                    && playback.account_id.as_ref()
                        == state
                            .accounts
                            .as_ref()
                            .and_then(|a| a.active_account_id.as_ref())
            })
            && !self.end.handled
            && !self.stopped()
            && !self.is_loading()
            && !self.awaiting_start
            && !self.asked
            && (pause_during_seek || self.seeking.is_none())
            && self
                .progress
                .is_some_and(|p| matches!(p.state, "playing" | "paused") && !p.buffering)
    }

    /// System controls see accepted position; an optimistic slider value is not a media-clock
    /// sample. Preserve the UI/tray snapshot's existing behavior.
    fn system_snapshot(&self, cx: &gpui::App, pause_during_seek: bool) -> MediaSnapshot {
        let mut snapshot = self.snapshot(cx);
        snapshot.current_time = self.progress.map_or(0., |p| p.position);
        snapshot.is_paused = !self.progress.is_some_and(|p| p.playing());
        if !self
            .generation
            .is_some_and(|g| self.system_ready(g, cx, pause_during_seek))
        {
            snapshot.transition = PlaybackTransition::Releasing;
        }
        snapshot
    }

    /// A media key, a headset, or a button of the system's own. It asks; what the app itself would
    /// refuse is refused here. A generation-tagged native request is checked again here.
    fn pressed(&mut self, generation: u64, press: MediaCommand, cx: &mut Context<Self>) {
        // An explicit Pause/Stop can stop the current acknowledged hearing even while its
        // seek settles. It does not initiate playback or change tracks. All other commands
        // still wait for the position to be acknowledged.
        let pause_during_seek = matches!(&press, MediaCommand::Pause {} | MediaCommand::Stop {});
        if !self.system_ready(generation, cx, pause_during_seek) {
            return;
        }
        let snapshot = self.system_snapshot(cx, pause_during_seek);
        let can = CommandAvailability::from_snapshot(&snapshot);
        let Some(progress) = self.progress else {
            return;
        };
        let confirmed = if progress.playing() {
            media::MediaPlaybackState::Playing
        } else {
            media::MediaPlaybackState::Paused
        };
        let command = match press {
            MediaCommand::Play {} => Some(media::MediaCommand::Play),
            MediaCommand::Pause {} => Some(media::MediaCommand::Pause),
            MediaCommand::Stop {} => Some(media::MediaCommand::Stop),
            _ => None,
        };
        if let Some(command) = command {
            match media::explicit_transport(
                command,
                can,
                confirmed,
                self.listener_paused,
                self.asked,
            ) {
                Some(media::TransportAction::Play) => {
                    let now = self.now();
                    if self.hold.allows_system_play(now) {
                        self.state
                            .update(cx, |state, _| state.cancel_pending_transport());
                        self.listener_paused = false;
                        self.ask_to_play(generation, cx);
                        cx.notify();
                    }
                }
                Some(media::TransportAction::Pause) => {
                    self.state
                        .update(cx, |state, _| state.cancel_pending_transport());
                    self.listener_paused = true;
                    self.asked = false;
                    self.send(Command::Pause { generation });
                    cx.notify();
                }
                None => {}
            }
            return;
        }
        if self.hold.held {
            return;
        }
        match press {
            MediaCommand::Next {} if can.next => self.skip(true, cx),
            MediaCommand::Previous {} if can.previous => self.skip(false, cx),
            MediaCommand::SeekTo { position } if can.change_position => self.seek(position, cx),
            MediaCommand::SeekBy { offset } if can.change_position => {
                self.seek((progress.position + offset).max(0.), cx)
            }
            _ => {}
        }
    }

    fn skip(&mut self, forward: bool, cx: &mut Context<Self>) {
        let position = self.position();
        self.state.update(cx, |state, cx| {
            state.move_track(forward, false, position);
            cx.notify();
        });
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    // ---- Sleep timer --------------------------------------------------------------------------

    /// Pauses the music after `minutes`, or not at all. It pauses rather than quits, so the queue
    /// is where it was.
    pub fn set_sleep_timer(&mut self, minutes: Option<u64>, cx: &mut Context<Self>) {
        self.sleep_timers += 1;
        let timer = self.sleep_timers;
        self.sleep_at = minutes.map(|minutes| Instant::now() + Duration::from_secs(minutes * 60));
        cx.notify();
        let Some(minutes) = minutes else { return };
        cx.spawn(async move |this, cx| {
            let wait = Duration::from_secs(minutes * 60);
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |player, cx| {
                if player.sleep_timers == timer {
                    player.sleep_at = None;
                    player.pause(cx);
                    player.state.update(cx, |state, cx| {
                        state.say("Sleep timer paused the music.");
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    /// "Sleep timer: 14 min left", and whether one is set.
    pub fn sleep_timer(&self, cx: &gpui::App) -> (String, bool) {
        let left = self
            .sleep_at
            .map(|at| at.saturating_duration_since(Instant::now()).as_secs_f64());
        let at_end = self.state.read(cx).queue_controls().sleep_at_end;
        (
            player_text::sleep_timer(left, at_end),
            left.is_some() || at_end,
        )
    }

    /// A page that loads and never plays is asked to, then given up on, so "loading" can never
    /// become a permanent spinner.
    fn watch_start(&mut self, cx: &mut Context<Self>) {
        self.starts += 1;
        self.start.begin();
        let (request, start) = (self.request, self.starts);
        cx.spawn(async move |this, cx| {
            let began = cx.background_executor().now();
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let watching = this.update(cx, |player, cx| {
                    if (player.request, player.starts) != (request, start) {
                        return false;
                    }
                    let waited = (cx.background_executor().now() - began).as_secs_f64();
                    let (started, paused) = (!player.awaiting_start, player.listener_paused);
                    match player.start.step(waited, started, paused) {
                        StartStep::Wait => return true,
                        StartStep::Nudge => {
                            if let Some(generation) = player.generation {
                                player.send(Command::Play { generation });
                            }
                            return true;
                        }
                        StartStep::Done => {}
                        // It did play: the connection is the likely cause, and the next song
                        // would only fail the same way.
                        StartStep::Skip if player.reviving => {
                            player.keep(PlaybackInterruption::Stalled.message(false), cx)
                        }
                        StartStep::Skip => player.refused(cx),
                        // The page keeps its advertisement, which may still start, and the queue
                        // goes on waiting for it.
                        StartStep::Keep(problem @ StartProblem::Advertisement) => {
                            player.awaiting_start = false;
                            player.problem = Some(problem.message().into());
                            cx.notify();
                        }
                        StartStep::Keep(problem) => player.keep(problem.message(), cx),
                    }
                    false
                });
                if !watching.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether the page should be reporting now. A paused page may slow down to a report a minute,
    /// one that is loading is the start watch's, and one left at the end of the queue is done.
    fn expects_reports(&self) -> bool {
        let playing = self.progress.is_some_and(|last| last.playing());
        self.generation.is_some()
            && !self.listener_paused
            && !self.hold.held
            && !self.stopped()
            && (self.asked || (playing && !self.awaiting_start && !self.end.handled))
    }

    /// Counts the seconds the page says nothing, for as long as it should be saying something. A
    /// page whose process died never says so itself.
    fn listen(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.listening, true) {
            return;
        }
        cx.spawn(async move |this, cx| loop {
            let before = cx.background_executor().now();
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let listening = this.update(cx, |player, cx| {
                let passed = (cx.background_executor().now() - before).as_secs_f64();
                player.listening = player.expects_reports();
                if !player.listening {
                    player.watch.reported();
                } else if player.watch.silent(passed) {
                    player.page_died(cx);
                }
                player.listening
            });
            if !listening.unwrap_or(false) {
                break;
            }
        })
        .detach();
    }

    fn page_died(&mut self, cx: &mut Context<Self>) {
        let advertisement = self.progress.is_some_and(|last| last.advertisement);
        match self.recovery.page_died(advertisement, self.position()) {
            StallStep::Reload { .. } => self.reload(cx),
            // The page keeps its advertisement, which may still go on.
            _ if advertisement => {
                self.problem = Some(PlaybackInterruption::Stalled.message(true).into())
            }
            _ => self.keep(PlaybackInterruption::Stalled.message(false), cx),
        }
        cx.notify();
    }

    /// Stops on a song that is not starting and keeps it, for the listener to try again.
    fn keep(&mut self, problem: &'static str, cx: &mut Context<Self>) {
        if let Some(generation) = self.generation {
            self.send(Command::Pause { generation });
        }
        self.stop(problem, cx);
    }

    /// The official player will not play this song: say so, and let the queue move on.
    fn refused(&mut self, cx: &mut Context<Self>) {
        self.awaiting_start = false;
        if let Some(generation) = self.generation {
            self.send(Command::Pause { generation });
        }
        if let Some(song) = self.song.clone() {
            self.state
                .update(cx, |state, _| state.report_refused(&song));
        }
        self.ended(cx);
    }

    fn ended(&mut self, cx: &mut Context<Self>) {
        self.awaiting_start = false;
        self.asked = false;
        self.place.reset();
        self.state.update(cx, |state, cx| {
            state.move_track(true, true, 0.);
            cx.notify();
        });
        cx.notify();
    }

    /// The queue asks this before any change of song.
    fn advertising(&self, advertisement: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if state.advertisement != advertisement {
                state.advertisement = advertisement;
                cx.notify();
            }
        });
    }

    pub fn can_toggle(&self) -> bool {
        self.song.is_some() && self.host.is_some()
    }

    pub fn can_start_restored(&self) -> bool {
        self.generation.is_none() && !self.leasing && self.can_toggle()
    }

    /// The page stopped the song, or stalled for good, and Play brings it back.
    fn stopped(&self) -> bool {
        self.watch.interruption().is_some() && !self.recovery.recovering()
    }

    pub fn is_playing(&self) -> bool {
        !self.listener_paused
            && !self.stopped()
            && self.progress.is_some_and(|progress| progress.playing())
    }

    pub fn is_loading(&self) -> bool {
        playback::shows_loading(
            self.awaiting_start || self.recovery.recovering(),
            !self.stopped() && self.progress.is_some_and(|progress| progress.buffering),
            self.listener_paused,
        )
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        // During a transition, allow only an explicit pause of the existing hearing. In
        // particular, a stopped-but-still-loading page would otherwise enter recovery below
        // rather than pause. Never make a new lease or resume one being handed back.
        if self.account_transition_in_progress(cx) {
            if !self.quieting && (self.is_playing() || self.is_loading()) {
                self.state
                    .update(cx, |state, _| state.cancel_pending_transport());
                self.listener_paused = true;
                self.asked = false;
                if let Some(generation) = self.generation {
                    self.send(Command::Pause { generation });
                }
                cx.notify();
            }
            return;
        }
        // Play/Pause is a newer listener intent than an unfulfilled page or radio move.
        self.state
            .update(cx, |state, _| state.cancel_pending_transport());
        let Some(generation) = self.generation else {
            // Put back at launch, or stopped: it is asked for as a chosen song is, and goes on
            // from where it was. While its lease is on the way, the press is about what happens
            // then.
            match self.song.clone() {
                Some(song) if !self.awaiting_start => self.claim(song, cx),
                _ => {
                    self.listener_paused = !self.listener_paused;
                    if !self.listener_paused {
                        // Explicit Play releases a sleep hold even before Rust grants the lease.
                        self.hold.release();
                    }
                    self.watch_resumed_start(cx);
                }
            }
            cx.notify();
            return;
        };
        if let Some(interruption) = self.watch.interruption().filter(|_| self.stopped()) {
            self.go_on(interruption, generation, cx);
            return;
        }
        let pause = self.is_playing() || self.is_loading();
        self.listener_paused = pause;
        if pause {
            self.asked = false;
            self.send(Command::Pause { generation });
        } else {
            self.hold.release();
            self.ask_to_play(generation, cx);
        }
        self.watch_resumed_start(cx);
        cx.notify();
    }

    /// The listener's Play, on a page that has the song. One that died while paused is only found out
    /// now. A song still loading, or loaded again after the queue ended, may well take its time.
    fn ask_to_play(&mut self, generation: u64, cx: &mut Context<Self>) {
        self.send(Command::Play { generation });
        self.asked = !self.awaiting_start && !self.end.handled;
        if self.asked {
            self.listen(cx);
        }
    }

    /// Play, on a song that the page stopped. It did play, so if it does not start now it is kept
    /// and never skipped.
    fn go_on(
        &mut self,
        interruption: PlaybackInterruption,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let (duration, advertisement) = self
            .progress
            .map_or((0., false), |last| (last.duration, last.advertisement));
        let in_place = interruption.only_paused(duration);
        if advertisement && !in_place {
            // Going on from the song's place could pass over the advertisement.
            if let Some(song) = self.song.clone() {
                self.play(song, cx);
            }
            return;
        }
        self.listener_paused = false;
        self.hold.release();
        self.recovery.reset();
        self.problem = None;
        if in_place {
            self.watch.reset();
            self.ask_to_play(generation, cx);
            self.awaiting_start = true;
            self.reviving = true;
            self.watch_start(cx);
        } else {
            self.reload(cx);
        }
        cx.notify();
    }

    /// Loads the song again under the same lease, to go on from where it was.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.watch.reset();
        self.asked = false;
        self.awaiting_start = true;
        self.reviving = true;
        self.load();
        self.watch_start(cx);
    }

    /// A pause ends the watch on a song that has not started, so asking for it again begins one.
    fn watch_resumed_start(&mut self, cx: &mut Context<Self>) {
        if self.awaiting_start && !self.listener_paused {
            self.watch_start(cx);
        }
    }

    /// Where the song is, or where a seek is taking it.
    pub fn position(&self) -> f64 {
        let confirmed = self.progress.map_or(0., |progress| progress.position);
        match &self.seeking {
            Some(seek) => {
                let waited = seek.requested_at.elapsed().as_secs_f64();
                playback::settle_seek(confirmed, seek.position, waited).shown
            }
            None => confirmed,
        }
    }

    pub fn duration(&self) -> f64 {
        self.progress.map_or(0., |progress| progress.duration)
    }

    /// Never during an advertisement: moving along one would be skipping it.
    pub fn can_seek(&self) -> bool {
        self.generation.is_some()
            && self.progress.is_some_and(|progress| {
                let (duration, ad) = (progress.duration, progress.advertisement);
                playback::is_seekable(duration, Owner::OfficialWebView, ad)
            })
    }

    pub fn seek(&mut self, position: f64, cx: &mut Context<Self>) {
        let target = playback::clamp_seek(position, self.duration()).filter(|_| self.can_seek());
        let (Some(generation), Some(position)) = (self.generation, target) else {
            return;
        };
        self.send(Command::Seek {
            generation,
            position,
        });
        self.landing = None; // An explicit new seek supersedes a saved place.
        self.seeking = Some(PendingSeek {
            position,
            requested_at: Instant::now(),
        });
        self.place.move_to(position);
        // Forget the old spot's timer, not the retries already spent on this song and lease.
        self.watch.reset();
        self.recovery.clear_stall();
        cx.notify();
    }

    /// Previous, once a song is past its first seconds.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        // A song that stopped has nothing to seek in, and still starts over at the next Play.
        self.place.reset();
        self.seek(0., cx);
        // A Previous order may have been queued before the account change began. Its seek
        // must not release a pause while the old lease is waiting to be handed back.
        if self.account_transition_in_progress(cx) {
            return;
        }
        if let (Some(generation), true) = (self.generation, self.listener_paused) {
            self.listener_paused = false;
            self.ask_to_play(generation, cx);
            self.watch_resumed_start(cx);
        }
    }

    /// The sleep timer's "end of this song".
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        // A timer may fire while the current song has already ended and a read is pending.
        self.state
            .update(cx, |state, _| state.cancel_pending_transport());
        // A page that stalled for good may still find its stream again, and must stay quiet then.
        let stalled = self.stopped() && self.progress.is_some_and(|last| last.playing());
        if let Some(generation) = self.generation.filter(|_| stalled) {
            self.listener_paused = true;
            self.send(Command::Pause { generation });
            cx.notify();
        } else if self.is_playing() || self.is_loading() {
            self.toggle(cx);
        }
    }

    pub fn volume_position(&self) -> f64 {
        playback::volume_position(self.heard_gain())
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let position = if self.muted || self.gain == 0. {
            // Unmuting a slider left at nothing still makes a sound.
            playback::volume_position(self.gain).max(0.1)
        } else {
            0.
        };
        let gain = self.gain;
        let muted = !self.muted && self.gain > 0.;
        self.set_volume_position(position, cx);
        if muted {
            (self.gain, self.muted) = (gain, true);
        }
    }

    pub fn nudge_volume(&mut self, by: f64, cx: &mut Context<Self>) {
        let position = (self.volume_position() + by).clamp(0., 1.);
        self.set_volume_position(position, cx);
    }

    fn heard_gain(&self) -> f64 {
        if self.muted {
            0.
        } else {
            self.gain
        }
    }

    /// Takes up the stored volume once. One the listener has set since is theirs.
    pub fn adopt_volume(&mut self, gain: f64, muted: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.volume_known, true) {
            return;
        }
        (self.gain, self.muted) = (gain.clamp(0., 1.), muted);
        self.send_volume();
        cx.notify();
    }

    pub fn set_volume_position(&mut self, position: f64, cx: &mut Context<Self>) {
        self.gain = playback::volume_gain(position);
        self.muted = false;
        self.volume_known = true;
        self.send_volume();
        self.volume_changes += 1;
        let change = self.volume_changes;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(VOLUME_SETTLES).await;
            let _ = this.update(cx, |player, cx| {
                if player.volume_changes == change {
                    let (gain, muted) = (player.gain, player.muted);
                    player
                        .state
                        .update(cx, |state, _| state.remember_volume(gain, muted));
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn send_volume(&mut self) {
        if let Some(generation) = self.generation {
            let volume = self.heard_gain();
            self.send(Command::Volume { generation, volume });
        }
    }

    fn send(&mut self, command: Command) {
        #[cfg(test)]
        if let Some(sent) = &mut self.sent {
            sent.push(command.clone());
        }
        if let Some(host) = &mut self.host {
            host.send(&command);
        }
    }

    /// Loads the song under the granted lease, once there is both a lease and an open profile.
    /// The two arrive in either order. It starts from the place that was kept, if any.
    fn load(&mut self) {
        let (Some(song), Some(generation)) = (&self.song, self.generation) else {
            return;
        };
        let start_position = self.place.load();
        self.presented = None;
        let load = Command::Load {
            generation,
            video_id: song.video_id.clone(),
            start_position,
            volume: self.heard_gain(),
            title: Some(song.title.clone()),
        };
        self.send(load);
        if self.listener_paused {
            self.send(Command::Pause { generation });
        }
    }

    fn stop(&mut self, problem: &'static str, cx: &mut Context<Self>) {
        self.withdraw();
        self.generation = None;
        self.awaiting_start = false;
        // No sample will come to settle a recovery, which would show as loading for good.
        self.recovery.reset();
        self.watch.reset();
        self.progress = None;
        self.seeking = None;
        self.problem = Some(problem.into());
        self.advertising(false, cx);
        cx.notify();
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        if let Update::Quiet(generation) = update {
            self.leasing = false;
            self.quieting = false;
            self.state.update(cx, |state, cx| {
                state.quieted(generation);
                cx.notify();
            });
            return;
        }
        if let Update::Granted { request, .. } | Update::Refused { request } = &update {
            self.leasing = false;
            if *request != self.request || self.quieting {
                if let Some(client) = self.client.clone() {
                    self.take_lease(client);
                }
                return;
            }
        }
        match update {
            Update::Granted {
                request,
                generation,
            } if request == self.request => {
                self.generation = Some(generation);
                if self.profile_open {
                    self.load();
                }
            }
            Update::Refused { request } if request == self.request && self.generation.is_none() => {
                self.stop("Goosic could not start playback", cx);
            }
            Update::Acknowledged { state, progress } => {
                if Some(state.generation) != self.generation {
                    return;
                }
                let generation = state.generation;
                // The state is told of no sample, only of what one changes in it: everything on
                // screen is built again when it changes. What shows the time hears the player.
                let current = self
                    .state
                    .update(cx, |shell, _| shell.report_playback(state))
                    .unwrap_or(false);
                if !current {
                    return;
                }
                if let Some(song) = self.song.as_ref().filter(|_| !progress.advertisement) {
                    let (video_id, length) = (song.video_id.as_str(), progress.duration);
                    let _ = self.state.update(cx, |state, cx| {
                        if state.measured_length(video_id, length) {
                            cx.notify();
                        }
                    });
                }
                if self.start.observe(
                    progress.state,
                    progress.position,
                    progress.buffering,
                    progress.advertisement,
                ) {
                    self.awaiting_start = false;
                    self.restarts = 0;
                    self.problem = None;
                }
                if self.hold.held {
                    // An ended/paused sample under the wake hold still belongs to a paused play.
                    self.listener_paused = true;
                    self.asked = false;
                }
                if self.hold.should_repause(progress.state, self.now()) {
                    self.send(Command::Pause { generation });
                }
                // An ad's position is not confirmation of a seek in the song.
                if !progress.advertisement
                    && self
                        .seeking
                        .is_some_and(|seek| seek.is_settled_by(progress.position, Instant::now()))
                {
                    self.seeking = None;
                }
                self.progress = Some(progress);
                self.observe_landing(progress, cx);
                self.advertising(progress.advertisement, cx);
                let verdict = observe_play_end(
                    &mut self.end,
                    progress,
                    self.seeking.is_some(),
                    self.listener_paused,
                    &self.hold,
                );
                if verdict.resume {
                    self.send(Command::Play { generation });
                }
                if verdict.advance {
                    self.ended(cx);
                } else {
                    if !self.end.handled {
                        if self.seeking.is_some() {
                            self.place
                                .observe_while_seeking(progress.state, progress.advertisement);
                        } else {
                            self.place.observe(
                                progress.state,
                                progress.position,
                                progress.buffering,
                                progress.advertisement,
                            );
                        }
                        if progress.playing() {
                            self.asked = false;
                            self.listen(cx);
                        }
                    }
                    self.watch_stall(progress, generation, cx);
                }
                cx.notify();
            }
            Update::SampleRefused { generation } if Some(generation) == self.generation => {
                self.send(Command::Pause { generation });
                self.stop("Playback stopped because Goosic lost the player", cx);
            }
            _ => {}
        }
    }

    /// A song whose stream stops arriving is brought back before the listener is told.
    fn watch_stall(&mut self, progress: Progress, generation: u64, cx: &mut Context<Self>) {
        if self.seeking.is_some() {
            return;
        }
        let now = Instant::now();
        let change = self.watch.observe(
            &WatchSample {
                state: progress.state,
                position: progress.position,
                duration: progress.duration,
                is_advertisement: progress.advertisement,
                listener_paused: self.listener_paused,
                pause_requested: false,
            },
            now,
        );
        let interruption = self.watch.interruption();
        let stalled = interruption == Some(PlaybackInterruption::Stalled);
        let step = self
            .recovery
            .step(stalled, progress.advertisement, progress.position, now);
        match step {
            StallStep::Reseek { position } => self.send(Command::Seek {
                generation,
                position: self.place.seek_from(position),
            }),
            // Not from the sample's position, which is 0 once the page has emptied its player.
            StallStep::Reload { .. } => {
                self.reload(cx);
                return;
            }
            // Said below, and no longer shown as loading.
            StallStep::GiveUp => self.awaiting_start = false,
            StallStep::Wait => {}
        }
        match interruption {
            Some(kind) if !self.recovery.recovering() => {
                self.problem = Some(
                    kind.message_for(progress.advertisement, progress.duration)
                        .into(),
                );
            }
            None if change == WatchChange::Recovered => self.problem = None,
            _ => {}
        }
    }

    fn hear(&mut self, heard: Heard, cx: &mut Context<Self>) {
        let event = match heard {
            Heard::Event(event) => event,
            Heard::Gone => {
                self.host = None;
                self.profile_open = false;
                self.release();
                self.stop("The playback host stopped. Play to start it again.", cx);
                self.state.update(cx, |state, cx| {
                    state.host_gone();
                    cx.notify();
                });
                self.restart_host(cx);
                return;
            }
        };
        if let Event::Ready { engine } = &event {
            // The state waits for this one as well, to open the profile.
            self.presents = matches!(engine, Engine::WKWebView);
        }
        match event {
            Event::Media { generation, press } if Some(generation) == self.generation => {
                self.pressed(generation, press, cx)
            }
            Event::Sample {
                generation,
                sequence,
                state,
                position,
                duration,
                advertisement,
                buffering,
                ..
            } => {
                if Some(generation) == self.generation {
                    self.watch.reported();
                }
                let Some(client) = &self.client else { return };
                let progress = Progress {
                    state: match state {
                        State::Playing => "playing",
                        State::Paused => "paused",
                        State::Ended => "ended",
                    },
                    position,
                    duration,
                    advertisement,
                    buffering,
                };
                let sample = RequestPayload {
                    owner: Some(Owner::OfficialWebView),
                    generation: Some(generation),
                    sequence: Some(sequence.get()),
                    marker: Some(
                        if advertisement {
                            "advertisement"
                        } else {
                            "audio"
                        }
                        .into(),
                    ),
                    ..Default::default()
                };
                let updates = self.updates.clone();
                client.send("playback.sample", sample, move |answer| {
                    let update = match lease(answer.ok()) {
                        Some(state) => Update::Acknowledged { state, progress },
                        None => Update::SampleRefused { generation },
                    };
                    let _ = updates.unbounded_send(update);
                });
            }
            // A page still loading answers a request to play like one that refuses it, or not at
            // all. The start watch tells them apart, and gives up on the one that refuses.
            Event::PlayOutcome {
                outcome: Outcome::Failed,
                ..
            }
            | Event::Error {
                code: Code::Timeout,
                request_id: None,
            } if self.awaiting_start => {}
            Event::PlayOutcome {
                generation,
                outcome: Outcome::Blocked | Outcome::Failed,
            } if Some(generation) == self.generation => {
                self.awaiting_start = false;
                self.asked = false;
                self.problem = Some(StartProblem::WouldNotPlay.message().into());
                cx.notify();
            }
            Event::MovedOn {
                generation,
                outcome,
            } if Some(generation) == self.generation => {
                if !automatic_movement_allowed(self.listener_paused, &self.hold) {
                    // The host has already paused the stray page. Keep the queue entry and the
                    // refusal budget: explicit Play will ask it for the granted track again.
                    self.listener_paused = true;
                    self.asked = false;
                    cx.notify();
                    return;
                }
                match outcome {
                    Moved::Ended if self.end.page_ended(true) => self.ended(cx),
                    // An early switch the host cannot adopt is a refusal without waiting for the
                    // start deadline. It must spend the same refusal budget as that deadline.
                    Moved::Refused => match self.start.refused_track() {
                        StartStep::Skip => self.refused(cx),
                        StartStep::Keep(problem) => self.keep(problem.message(), cx),
                        _ => unreachable!("a refused track either skips or keeps its place"),
                    },
                    Moved::Ended => {}
                }
            }
            Event::Error {
                code: Code::NoProfile,
                request_id: None,
            } if self.awaiting_start => {
                self.stop("The official player could not open", cx);
            }
            // Accounts and the library are the state's.
            other => self.state.update(cx, |state, cx| {
                state.hear(other);
                cx.notify();
            }),
        }
    }

    /// Gives the lease back after the host is lost.
    fn release(&self) {
        if let (Some(client), Some(generation)) = (&self.client, self.generation) {
            let payload = RequestPayload {
                owner: Some(Owner::OfficialWebView),
                generation: Some(generation),
                ..Default::default()
            };
            client.send("playback.release", payload, |_| {});
        }
    }
}

/// The state in an answer Rust gave its consent to.
fn lease(answer: Option<goosic_protocol::ResponseEnvelope>) -> Option<PlaybackState> {
    answer.filter(|answer| answer.ok)?.payload?.state
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext as _;

    #[gpui::test]
    fn system_transport_only_acts_on_current_confirmed_intent(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        report(&player, at("playing", 30.), cx);
        told(&player, cx);
        player.update(cx, |player, cx| {
            player.pressed(999, MediaCommand::Pause {}, cx);
            player.pressed(1, MediaCommand::Pause {}, cx);
            player.pressed(1, MediaCommand::Pause {}, cx);
            player.pressed(1, MediaCommand::Play {}, cx);
            assert!(player.listener_paused);
        });
        assert_eq!(told(&player, cx), [Command::Pause { generation: 1 }]);
        report(&player, at("paused", 30.), cx);
        told(&player, cx);
        player.update(cx, |player, cx| {
            player.pressed(1, MediaCommand::Play {}, cx);
            player.pressed(1, MediaCommand::Play {}, cx);
            player.pressed(1, MediaCommand::Pause {}, cx);
            assert!(!player.listener_paused);
        });
        assert_eq!(told(&player, cx), [Command::Play { generation: 1 }]);

        report(&player, at("playing", 31.), cx);
        told(&player, cx);
        player.update(cx, |player, cx| {
            player.awaiting_start = true;
            player.pressed(1, MediaCommand::Play {}, cx);
            player.pressed(1, MediaCommand::Pause {}, cx);
            player.awaiting_start = false;
            player.quieting = true;
            player.pressed(1, MediaCommand::Pause {}, cx);
            player.quieting = false;
            player.profile_open = false;
            player.pressed(1, MediaCommand::Pause {}, cx);
        });
        assert_eq!(told(&player, cx), []);
        player.update(cx, |player, cx| {
            player.profile_open = true;
            player.state.update(cx, |state, _| {
                state.player.as_mut().unwrap().account_id = Some("other-account".into());
            });
            player.pressed(1, MediaCommand::Pause {}, cx);
            player.state.update(cx, |state, _| {
                state.player.as_mut().unwrap().account_id = None
            });
            player.hold.sleeping(true);
            player.listener_paused = true;
            player.progress = Some(at("paused", 31.));
            player.pressed(1, MediaCommand::Play {}, cx);
            assert!(player.listener_paused && player.hold.held);
        });
        assert_eq!(told(&player, cx), []);
    }

    #[gpui::test]
    fn timeline_drag_and_native_seek_actions_belong_to_the_acknowledged_lease(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::prelude::*;

        struct TimelineFixture(Entity<Player>);

        impl gpui::Render for TimelineFixture {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                gpui::div()
                    .size_full()
                    .child(crate::player_bar::timeline(&self.0, cx).large())
            }
        }

        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = goosic_gpui_kit::Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let (_, player) = playing_one(cx);
        report(&player, at("paused", 25.), cx);
        told(&player, cx);
        let (_, cx) = cx.add_window_view(|_, _| TimelineFixture(player.clone()));
        cx.simulate_resize(gpui::size(gpui::px(600.), gpui::px(150.)));
        cx.simulate_accessibility_activation();
        cx.run_until_parked();

        let redraw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };
        let node = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, _| {
                let json = window.debug_a11y_tree_json().unwrap();
                let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
                let node = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .find(|node| node["aria"]["label"] == "Playback position")
                    .unwrap();
                accesskit::NodeId(node["accesskit_id"].as_str().unwrap().parse().unwrap())
            })
        };
        let at_fraction = |fraction: f32, cx: &mut gpui::VisualTestContext| {
            let bounds = cx
                .debug_bounds("timeline-track")
                .expect("rendered seek track");
            assert!(bounds.size.width > gpui::px(0.));
            gpui::point(
                bounds.left() + bounds.size.width * fraction,
                bounds.center().y,
            )
        };
        let down = |fraction, cx: &mut gpui::VisualTestContext| {
            let point = at_fraction(fraction, cx);
            cx.simulate_mouse_down(point, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
        };
        let up = |fraction, cx: &mut gpui::VisualTestContext| {
            let point = at_fraction(fraction, cx);
            cx.simulate_mouse_up(point, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.run_until_parked();
        };
        let native_seek = |id, value, cx: &mut gpui::VisualTestContext| {
            cx.simulate_accessibility_action(accesskit::ActionRequest {
                action: accesskit::Action::SetValue,
                target_tree: accesskit::TreeId::ROOT,
                target_node: id,
                data: Some(accesskit::ActionData::NumericValue(value)),
            });
            cx.run_until_parked();
        };
        let seeks = |cx: &mut gpui::VisualTestContext| {
            told(&player, &mut cx.cx)
                .into_iter()
                .filter_map(|command| match command {
                    Command::Seek {
                        generation,
                        position,
                    } => Some((generation, position)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        let old = node(cx);
        down(0.25, cx);
        assert!(seeks(cx).is_empty(), "seek only on release");
        // An ordinary acknowledged sample (including a duration correction) keeps the
        // same interaction identity, and a held drag still commits to that lease.
        let mut corrected = at("paused", 26.);
        corrected.duration = 220.;
        report(&player, corrected, &mut cx.cx);
        redraw(cx);
        assert_eq!(node(cx), old);
        up(0.5, cx);
        let sent = seeks(cx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, 1);
        assert!((sent[0].1 - 110.).abs() < 0.1);

        down(0.7, cx);
        // The next recording has an independently acknowledged lease before release.
        player.update(cx, |player, cx| {
            player.song = Some(song("next-song"));
            player.generation = Some(2);
            player.seeking = None;
            cx.notify();
        });
        report(&player, at("paused", 15.), &mut cx.cx);
        redraw(cx);
        let current = node(cx);
        assert_ne!(current, old);
        up(0.8, cx);
        assert!(
            seeks(cx).is_empty(),
            "old release must not seek the next song"
        );
        assert_eq!(player.read_with(cx, |player, _| player.position()), 15.);
        native_seek(old, 80., cx);
        assert!(seeks(cx).is_empty(), "stale native SetValue must be inert");

        native_seek(current, 45., cx);
        assert_eq!(seeks(cx), [(2, 45.)]);
        down(0.25, cx);
        up(0.5, cx);
        let sent = seeks(cx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, 2);
        assert!((sent[0].1 - 100.).abs() < 0.1);
    }

    #[gpui::test]
    fn native_pause_and_stop_honour_the_current_lease_during_a_seek(cx: &mut gpui::TestAppContext) {
        for press in [MediaCommand::Pause {}, MediaCommand::Stop {}] {
            let (state, player) = queue_of(&["s0", "s1"], cx);
            report(&player, at("playing", 30.), cx);
            told(&player, cx);
            let generation = player.update(cx, |player, cx| {
                player.seek(90., cx);
                player.generation.unwrap()
            });
            assert_eq!(
                told(&player, cx),
                [Command::Seek {
                    generation,
                    position: 90.
                }]
            );

            player.update(cx, |player, cx| {
                // No broader permission to play, change tracks or replace the pending seek.
                player.pressed(generation + 1, MediaCommand::Pause {}, cx);
                player.pressed(generation, MediaCommand::Play {}, cx);
                player.pressed(generation, MediaCommand::Next {}, cx);
                player.pressed(generation, MediaCommand::Previous {}, cx);
                player.pressed(generation, MediaCommand::SeekTo { position: 120. }, cx);
                assert!(!player.listener_paused);
                assert_eq!(player.seeking.unwrap().position, 90.);

                player.pressed(generation, press, cx);
                assert!(player.listener_paused);
                assert_eq!(player.seeking.unwrap().position, 90.);
                // Duplicate native Pause/Stop must not toggle playback back on.
                player.pressed(generation, press, cx);
            });
            assert_eq!(told(&player, cx), [Command::Pause { generation }]);
            state.read_with(cx, |state, _| {
                assert_eq!(state.current_track().unwrap().video_id, "s0");
            });
            report(&player, at("paused", 90.), cx);
            player.read_with(cx, |player, _| {
                assert!(player.seeking.is_none() && !player.is_playing());
            });
        }
    }

    include!("player/way_back_tests.rs");

    /// A player with a song under generation 1, and a host that writes down what it is told.
    fn playing_one(cx: &mut gpui::TestAppContext) -> (Entity<ShellState>, Entity<Player>) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        player.update(cx, |player, _| {
            player.song = Some(song("abcdefghijk"));
            player.generation = Some(1);
            player.profile_open = true;
            player.problem = None;
            player.sent = Some(Vec::new());
        });
        (state, player)
    }

    fn song(video_id: &str) -> Track {
        Track {
            id: video_id.into(),
            title: "Afterglow".into(),
            subtitle: String::new(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: "3:20".into(),
            video_id: video_id.into(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn at(state: &'static str, position: f64) -> Progress {
        Progress {
            state,
            position,
            duration: 200.,
            advertisement: false,
            buffering: false,
        }
    }

    /// The page reports and Rust accepts it, as every half second.
    fn report(player: &Entity<Player>, progress: Progress, cx: &mut gpui::TestAppContext) {
        player.update(cx, |player, cx| {
            let last = player.state.read(cx).player.as_ref();
            let state = PlaybackState {
                account_id: None,
                owner: Owner::OfficialWebView,
                generation: player.generation.expect("a lease"),
                sample_sequence: last.map_or(0, |last| last.sample_sequence) + 1,
            };
            player.watch.reported();
            player.apply(Update::Acknowledged { state, progress }, cx);
        });
    }

    /// `seconds` go by, with the page saying the same thing all along, or nothing at all.
    fn pass(
        player: &Entity<Player>,
        seconds: u32,
        saying: Option<Progress>,
        cx: &mut gpui::TestAppContext,
    ) {
        for _ in 0..seconds {
            let live = player.read_with(cx, |player, _| player.generation.is_some());
            if let Some(progress) = saying.filter(|_| live) {
                report(player, progress, cx);
            }
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        }
    }

    /// What the host was told since this was last asked.
    fn told(player: &Entity<Player>, cx: &mut gpui::TestAppContext) -> Vec<Command> {
        player.update(cx, |player, _| {
            std::mem::take(player.sent.as_mut().expect("a host"))
        })
    }

    /// The player reads `ready` for itself, and the state opens no profile until it hears it too.
    #[gpui::test]
    fn the_state_hears_that_the_host_is_ready(cx: &mut gpui::TestAppContext) {
        // No program is there, so this player has no host of its own.
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        for (engine, presents) in [(Engine::WKWebView, true), (Engine::WebView2, false)] {
            state.update(cx, |state, _| state.host_gone());
            player.update(cx, |player, cx| {
                player.hear(Heard::Event(Event::Ready { engine }), cx);
                assert_eq!(player.presents, presents);
            });
            assert!(state.read_with(cx, |state, _| state.host_is_ready()));
        }
    }

    /// Nothing answers after the reload, as when the connection is gone.
    #[gpui::test]
    fn a_song_that_cannot_be_brought_back_is_kept_to_try_again(cx: &mut gpui::TestAppContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        player.update(cx, |player, cx| {
            player.generation = Some(1);
            player.awaiting_start = true;
            player.reviving = true;
            // The stall that asked for the reload.
            let now = Instant::now();
            player.recovery.step(true, false, 30., now);
            assert!(player.recovery.recovering());
            player.watch_start(cx);
        });
        let wait = |cx: &mut gpui::TestAppContext, seconds| {
            for _ in 0..seconds {
                cx.executor().advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
            }
        };
        wait(cx, 10);
        // Paused and asked for again: the wait starts over, and the first watch says nothing.
        player.update(cx, |player, cx| {
            player.toggle(cx);
            player.toggle(cx);
            assert!(player.is_loading());
        });
        wait(cx, 15);
        assert!(player.read_with(cx, |player, _| player.is_loading()));
        wait(cx, 35);
        player.read_with(cx, |player, _| {
            assert!(!player.is_loading() && player.generation.is_none());
            assert_eq!(
                player.problem.as_deref(),
                Some(StartProblem::NoPage.message())
            );
        });
    }

    /// A song has just been chosen and its page is loading.
    fn starting_one(cx: &mut gpui::TestAppContext) -> (Entity<ShellState>, Entity<Player>) {
        let (state, player) = playing_one(cx);
        player.update(cx, |player, cx| {
            player.awaiting_start = true;
            player.watch_start(cx);
        });
        (state, player)
    }

    fn hear_outcome(player: &Entity<Player>, outcome: Outcome, cx: &mut gpui::TestAppContext) {
        let answer = Event::PlayOutcome {
            generation: 1,
            outcome,
        };
        player.update(cx, |player, cx| player.hear(Heard::Event(answer), cx));
    }

    /// The queue was told that the song will not play, which is what moves it on.
    fn passed_over(state: &Entity<ShellState>, cx: &mut gpui::TestAppContext) -> bool {
        state.update(cx, |state, _| {
            let orders = state.take_orders();
            orders.iter().any(|order| {
                matches!(order, goosic_gpui::state::Order::Say(text) if text.contains("skipped"))
            })
        })
    }

    /// The host answers the nudge 2.5 s after it. A page with no media element yet, or one still
    /// waiting for data, answers the same as one that refused.
    #[gpui::test]
    fn a_song_still_loading_when_it_is_nudged_is_not_called_refused(cx: &mut gpui::TestAppContext) {
        let (_, player) = starting_one(cx);
        pass(&player, 5, None, cx);
        assert_eq!(
            told(&player, cx),
            [Command::Play { generation: 1 }],
            "the nudge"
        );
        hear_outcome(&player, Outcome::Failed, cx);
        player.read_with(cx, |player, _| {
            assert_eq!(player.problem, None, "it is only slow");
            assert!(player.is_loading());
        });
    }

    /// A page whose document has not arrived yet answers nothing, and the host says so.
    #[gpui::test]
    fn a_page_too_slow_to_answer_is_still_watched(cx: &mut gpui::TestAppContext) {
        let (state, player) = starting_one(cx);
        pass(&player, 9, None, cx);
        let timeout = Event::Error {
            code: Code::Timeout,
            request_id: None,
        };
        player.update(cx, |player, cx| player.hear(Heard::Event(timeout), cx));
        player.read_with(cx, |player, _| {
            assert_eq!(player.problem, None, "it is only slow");
            assert!(player.is_loading());
        });
        // It arrives in the end, and the song has its full time from then.
        pass(&player, 18, Some(at("paused", 0.)), cx);
        assert!(!passed_over(&state, cx));
        pass(&player, 5, Some(at("paused", 0.)), cx);
        assert!(passed_over(&state, cx));
    }

    #[gpui::test]
    fn a_song_that_never_starts_is_given_up_on_after_a_failed_nudge(cx: &mut gpui::TestAppContext) {
        let (state, player) = starting_one(cx);
        pass(&player, 5, Some(at("paused", 0.)), cx);
        hear_outcome(&player, Outcome::Failed, cx);
        pass(&player, 20, Some(at("paused", 0.)), cx);
        assert!(passed_over(&state, cx), "the queue was never told");
    }

    /// The same in a reload that was to bring a stalled song back: that one is kept, not skipped.
    #[gpui::test]
    fn a_reload_that_never_starts_ends_with_the_stall_message_after_a_failed_nudge(
        cx: &mut gpui::TestAppContext,
    ) {
        let (state, player) = starting_one(cx);
        player.update(cx, |player, _| player.reviving = true);
        pass(&player, 5, Some(at("paused", 0.)), cx);
        hear_outcome(&player, Outcome::Failed, cx);
        pass(&player, 20, Some(at("paused", 0.)), cx);
        player.read_with(cx, |player, _| {
            let stalled = PlaybackInterruption::Stalled.message(false);
            assert_eq!(player.problem.as_deref(), Some(stalled));
        });
        assert!(!passed_over(&state, cx));
    }

    /// Asking again cannot change the engine's autoplay policy, so this one is said at once.
    #[gpui::test]
    fn a_blocked_song_is_said_at_once(cx: &mut gpui::TestAppContext) {
        let (_, player) = starting_one(cx);
        pass(&player, 5, None, cx);
        hear_outcome(&player, Outcome::Blocked, cx);
        player.read_with(cx, |player, _| {
            assert!(player.problem.is_some() && !player.is_loading());
        });
    }

    /// `play()` makes an element say it is playing before it has any data. The page then swaps the
    /// source, which leaves it paused at the start.
    #[gpui::test]
    fn a_song_that_only_said_it_was_playing_is_asked_again(cx: &mut gpui::TestAppContext) {
        for buffering in [true, false] {
            let (_, player) = starting_one(cx);
            let claimed = Progress {
                buffering,
                ..at("playing", 0.)
            };
            pass(&player, 1, Some(claimed), cx);
            told(&player, cx);
            pass(&player, 6, Some(at("paused", 0.)), cx);
            let told = told(&player, cx);
            assert!(
                told.contains(&Command::Play { generation: 1 }),
                "nobody asked again, buffering {buffering}: {told:?}"
            );
            assert!(player.read_with(cx, |player, _| player.is_loading()));
        }
    }

    #[gpui::test]
    fn a_song_that_only_said_it_was_playing_is_given_up_on(cx: &mut gpui::TestAppContext) {
        let (state, player) = starting_one(cx);
        let claimed = Progress {
            buffering: true,
            ..at("playing", 0.)
        };
        pass(&player, 1, Some(claimed), cx);
        pass(&player, 25, Some(at("paused", 0.)), cx);
        assert!(passed_over(&state, cx), "it sits paused at 0:00 for good");
    }

    /// The deadline is for a silent page. One that says it is playing and has no data yet is slow,
    /// and a stall is what answers that.
    #[gpui::test]
    fn a_page_that_buffers_for_long_is_not_passed_over(cx: &mut gpui::TestAppContext) {
        let (state, player) = starting_one(cx);
        let slow = Progress {
            buffering: true,
            ..at("playing", 0.)
        };
        pass(&player, 30, Some(slow), cx);
        assert!(!passed_over(&state, cx));
        assert!(player.read_with(cx, |player, _| player.is_loading()));
        // Pausing after that long is a new silence, with its own time to end.
        pass(&player, 2, Some(at("paused", 0.)), cx);
        assert!(!passed_over(&state, cx));
        pass(&player, 25, Some(at("playing", 1.)), cx);
        assert!(!passed_over(&state, cx));
        player.read_with(cx, |player, _| {
            assert!(player.is_playing() && !player.is_loading());
        });
    }

    /// The deadline counts from the pause, and what the page said before it does not end the help.
    #[gpui::test]
    fn a_pause_after_long_buffering_is_asked_again_and_then_given_up_on(
        cx: &mut gpui::TestAppContext,
    ) {
        let (state, player) = starting_one(cx);
        let slow = Progress {
            buffering: true,
            ..at("playing", 0.)
        };
        pass(&player, 30, Some(slow), cx);
        assert_eq!(told(&player, cx), []);
        pass(&player, 18, Some(at("paused", 0.)), cx);
        assert_eq!(told(&player, cx), [Command::Play { generation: 1 }]);
        assert!(!passed_over(&state, cx), "20 s from the pause");
        pass(&player, 5, Some(at("paused", 0.)), cx);
        assert!(passed_over(&state, cx));
    }

    /// A page that died while it said it was playing is silent, whatever it said last.
    #[gpui::test]
    fn a_page_that_said_it_was_playing_and_fell_silent_is_given_up_on(
        cx: &mut gpui::TestAppContext,
    ) {
        let (state, player) = starting_one(cx);
        pass(&player, 1, Some(at("playing", 0.)), cx);
        pass(&player, 25, None, cx);
        assert!(passed_over(&state, cx));
    }

    /// Buffering for good is a stall. Once recovery has said so, nothing is loading any more.
    #[gpui::test]
    fn a_start_that_stalls_for_good_stops_showing_as_loading(cx: &mut gpui::TestAppContext) {
        let (state, player) = starting_one(cx);
        player.update(cx, |player, _| {
            let ago = |seconds| Instant::now() - Duration::from_secs(seconds);
            for seconds in [50, 40, 30] {
                // A seek, the reload, and the reload's own seek.
                player.recovery.step(true, false, 0., ago(seconds));
            }
            let still = WatchSample {
                state: "playing",
                position: 0.,
                duration: 200.,
                is_advertisement: false,
                listener_paused: false,
                pause_requested: false,
            };
            player.watch.observe(&still, ago(20));
        });
        report(&player, at("playing", 0.), cx);
        player.read_with(cx, |player, _| {
            let stalled = PlaybackInterruption::Stalled.message(false);
            assert_eq!(player.problem.as_deref(), Some(stalled));
            assert!(!player.is_loading());
        });
        pass(&player, 25, Some(at("paused", 0.)), cx);
        assert!(!passed_over(&state, cx), "the song is kept");
    }

    /// The page is working, and the song follows it however long it takes.
    #[gpui::test]
    fn an_advertisement_ends_the_wait_for_a_start(cx: &mut gpui::TestAppContext) {
        let (state, player) = starting_one(cx);
        let ad = Progress {
            advertisement: true,
            ..at("playing", 0.)
        };
        pass(&player, 30, Some(ad), cx);
        assert!(!passed_over(&state, cx));
        assert_eq!(told(&player, cx), []);
    }

    /// Pausing while it loads is the listener's choice, and nothing may undo it or skip the song.
    #[gpui::test]
    fn a_pause_while_loading_is_left_alone(cx: &mut gpui::TestAppContext) {
        let (state, player) = starting_one(cx);
        pass(&player, 1, None, cx);
        player.update(cx, |player, cx| player.toggle(cx));
        assert_eq!(told(&player, cx), [Command::Pause { generation: 1 }]);
        pass(&player, 30, Some(at("paused", 0.)), cx);
        assert_eq!(told(&player, cx), []);
        assert!(!passed_over(&state, cx));
        assert_eq!(
            player.read_with(cx, |player, _| player.problem.clone()),
            None
        );
    }

    #[gpui::test]
    fn in_app_controls_cannot_restart_the_previous_queue_while_accounts_change(
        cx: &mut gpui::TestAppContext,
    ) {
        use goosic_gpui::state::Order;
        use goosic_protocol::{AccountSummary, AccountsSnapshot};

        for release_pending in [false, true] {
            let (state, player) = playing_one(cx);
            let old = song("old-account-song");
            state.update(cx, |state, _| {
                let id = "11111111-1111-4111-8111-111111111111";
                state.accounts = Some(AccountsSnapshot {
                    active_account_id: Some(id.into()),
                    epoch: 1,
                    accounts: vec![AccountSummary {
                        id: id.into(),
                        webkit_profile_id: "22222222-2222-4222-8222-222222222222".into(),
                        display_name: "Example".into(),
                        email: None,
                        channel: None,
                        avatar_url: None,
                    }],
                });
                state.enqueue(old.clone(), false);
                state.take_orders();
                assert!(state.switch_account(None).is_ok());
                assert!(state.account_busy());
                assert_eq!(state.take_orders(), [Order::Quiet]);
                assert_eq!(state.current_track().unwrap().video_id, old.video_id);
            });
            player.update(cx, |player, cx| {
                player.manual_lease = true;
                // Quiet has taken the generation and cleared its presentation. Hold the
                // release/account reply deliberately so neither needs a service thread.
                player.generation = None;
                player.song = None;
                player.progress = None;
                player.quieting = release_pending;
                player.leasing = release_pending;
                let request = player.request;
                // The real Session shows the still-existing old queue just after Quiet.
                let current = player.state.read(cx).current_track().cloned();
                player.show(current.as_ref(), cx);
                // A stale click must still be harmless, even if the control was previously drawn.
                player.toggle(cx);
                assert_eq!(player.request, request, "toggle cannot ask for a new lease");
                assert!(!player.awaiting_start);
                assert!(
                    player.song.is_none(),
                    "do not present the old queue during Quiet"
                );

                // A play order delivered from the previous interface is no safer than a click.
                player.play(old.clone(), cx);
                assert_eq!(player.request, request);
                assert!(!player.awaiting_start);

                // Refused account change: restore the old queue without playing, and allow a new
                // deliberate Play after the transition has ended.
                player.quieting = false;
                player.leasing = false;
                player.state.update(cx, |state, _| state.quieted(None));
                assert!(!player.state.read(cx).account_busy());
                player.show(current.as_ref(), cx);
                assert_eq!(player.song.as_ref(), Some(&old));
                player.toggle(cx);
                assert_eq!(player.request, request + 1);
                assert!(player.awaiting_start && player.leasing);
            });
            assert!(!told(&player, cx)
                .iter()
                .any(|command| matches!(command, Command::Load { .. })));
        }
    }

    #[gpui::test]
    fn account_transition_only_blocks_starting_not_existing_pause_or_sign_in_window(
        cx: &mut gpui::TestAppContext,
    ) {
        use goosic_protocol::{AccountSummary, AccountsSnapshot};
        for signing_in in [false, true] {
            let (state, player) = playing_one(cx);
            state.update(cx, |state, _| {
                if signing_in {
                    state.accounts = Some(AccountsSnapshot::default());
                    state.hear(Event::Ready {
                        engine: Engine::WKWebView,
                    });
                    state.sign_in().unwrap();
                    assert!(state.account_busy());
                } else {
                    // A failed metadata read alone is not a mutation.
                    state.accounts_failed = true;
                }
            });
            player.update(cx, |player, cx| {
                player.progress = Some(at("paused", 20.));
                player.listener_paused = true;
                player.toggle(cx);
                assert!(!player.listener_paused);
            });
            assert_eq!(told(&player, cx), [Command::Play { generation: 1 }]);
        }

        // A separate guest session switches to another account; it can still pause the hearing
        // which has not yet been quieted, including if the host reported an advertisement.
        let (state, player) = playing_one(cx);
        state.update(cx, |state, _| {
            let id = "33333333-3333-4333-8333-333333333333";
            state.accounts = Some(AccountsSnapshot {
                accounts: vec![AccountSummary {
                    id: id.into(),
                    webkit_profile_id: "44444444-4444-4444-8444-444444444444".into(),
                    display_name: "Example".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
                ..Default::default()
            });
            state.switch_account(Some(id.into())).unwrap();
            assert!(state.account_busy());
        });
        player.update(cx, |player, cx| {
            player.progress = Some(Progress {
                advertisement: true,
                ..at("playing", 2.)
            });
            player.listener_paused = false;
            player.toggle(cx);
            assert!(player.listener_paused);
            // A second click must not reverse that pause while the profile changes.
            player.toggle(cx);
            assert!(player.listener_paused);
        });
        assert_eq!(told(&player, cx), [Command::Pause { generation: 1 }]);
    }

    #[gpui::test]
    fn queued_previous_seeks_but_never_resumes_during_account_transition(
        cx: &mut gpui::TestAppContext,
    ) {
        use goosic_gpui::state::Order;
        use goosic_protocol::{AccountSummary, AccountsSnapshot};

        for changing in [false, true] {
            let (state, player) = playing_one(cx);
            state.update(cx, |state, _| {
                let id = "11111111-1111-4111-8111-111111111111";
                state.accounts = Some(AccountsSnapshot {
                    active_account_id: Some(id.into()),
                    epoch: 1,
                    accounts: vec![AccountSummary {
                        id: id.into(),
                        webkit_profile_id: "22222222-2222-4222-8222-222222222222".into(),
                        display_name: "Example".into(),
                        email: None,
                        channel: None,
                        avatar_url: None,
                    }],
                });
                state.enqueue(song("seed"), false);
                state.take_orders();
                state.move_track(false, false, 30.);
                if changing {
                    state.switch_account(None).unwrap();
                    assert_eq!(state.take_orders(), [Order::SeekToStart, Order::Quiet]);
                } else {
                    assert_eq!(state.take_orders(), [Order::SeekToStart]);
                }
            });
            player.update(cx, |player, cx| {
                player.progress = Some(at("paused", 30.));
                player.listener_paused = true;
                // Session receives and carries out this queued Previous before Quiet.
                player.restart(cx);
                assert_eq!(player.listener_paused, changing);
            });
            let mut expected = vec![Command::Seek {
                generation: 1,
                position: 0.,
            }];
            if !changing {
                expected.push(Command::Play { generation: 1 });
            }
            assert_eq!(told(&player, cx), expected);
        }
    }

    #[gpui::test]
    fn stopped_but_loading_can_only_pause_during_account_transition(cx: &mut gpui::TestAppContext) {
        use goosic_protocol::{AccountSummary, AccountsSnapshot};

        let (state, player) = playing_one(cx);
        player.update(cx, |player, _| player.awaiting_start = true);
        // The buffering progress makes the page count as heard by the playback watch, while the
        // start watch still considers it loading. A subsequent unrequested pause interrupts it.
        report(
            &player,
            Progress {
                buffering: true,
                ..at("playing", 1.)
            },
            cx,
        );
        report(&player, at("paused", 1.), cx);
        player.update(cx, |player, _| {
            let now = Instant::now();
            let sample = WatchSample {
                state: "paused",
                position: 1.,
                duration: 200.,
                is_advertisement: false,
                listener_paused: false,
                pause_requested: false,
            };
            for seconds in [0, 6] {
                player
                    .watch
                    .observe(&sample, now + Duration::from_secs(seconds));
            }
            assert!(player.stopped() && player.is_loading());
        });
        state.update(cx, |state, _| {
            let id = "33333333-3333-4333-8333-333333333333";
            state.accounts = Some(AccountsSnapshot {
                accounts: vec![AccountSummary {
                    id: id.into(),
                    webkit_profile_id: "44444444-4444-4444-8444-444444444444".into(),
                    display_name: "Example".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
                ..Default::default()
            });
            state.switch_account(Some(id.into())).unwrap();
        });
        told(&player, cx);
        player.update(cx, |player, cx| {
            player.toggle(cx);
            assert!(player.listener_paused && !player.is_loading());
        });
        assert_eq!(told(&player, cx), [Command::Pause { generation: 1 }]);

        // If a lease request is still in flight, pause its intention without inventing a
        // generation or sending a command for the previous one.
        player.update(cx, |player, cx| {
            player.generation = None;
            player.awaiting_start = true;
            player.listener_paused = false;
            player.progress = None;
            player.toggle(cx);
            assert!(player.listener_paused && !player.is_loading());
            assert!(player.generation.is_none());
        });
        assert!(told(&player, cx).is_empty());
    }

    #[gpui::test]
    fn manual_service_fixture_waits_for_the_explicit_lease_answer(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        player.update(cx, |player, cx| {
            player.manual_lease = true;
            player.play(song("synthetic"), cx);
            assert!(player.client.is_none());
            assert!(player.leasing && player.awaiting_start && player.generation.is_none());
        });
        assert_eq!(
            loaded_at(&told(&player, cx)),
            None,
            "no load before a lease"
        );
        player.update(cx, |player, cx| {
            let request = player.request;
            player.apply(Update::Refused { request }, cx);
            assert!(!player.leasing && !player.is_loading() && player.generation.is_none());
        });
        assert_eq!(loaded_at(&told(&player, cx)), None, "no load after refusal");
        player.update(cx, |player, cx| {
            player.play(song("synthetic"), cx);
            assert!(player.leasing && player.generation.is_none());
            let request = player.request;
            player.apply(
                Update::Granted {
                    request,
                    generation: 2,
                },
                cx,
            );
            assert!(!player.leasing && player.generation == Some(2));
        });
        assert_eq!(loaded_at(&told(&player, cx)), Some(0.));
    }

    /// Does what `session.rs` does with the queue's orders, and Rust grants every lease. Answers
    /// the songs that were loaded.
    fn carry_out(
        state: &Entity<ShellState>,
        player: &Entity<Player>,
        cx: &mut gpui::TestAppContext,
    ) -> Vec<String> {
        use goosic_gpui::state::Order;
        let mut loaded = Vec::new();
        for order in state.update(cx, |state, _| state.take_orders()) {
            let Order::Play(track) = order else { continue };
            loaded.push(track.video_id.clone());
            player.update(cx, |player, cx| {
                player.play(track, cx);
                assert!(player.leasing && player.generation.is_none());
                let (request, generation) = (player.request, player.request + 1);
                player.apply(
                    Update::Granted {
                        request,
                        generation,
                    },
                    cx,
                );
            });
        }
        loaded
    }

    /// A queue of `songs`, whose first is loading.
    fn queue_of(
        songs: &[&str],
        cx: &mut gpui::TestAppContext,
    ) -> (Entity<ShellState>, Entity<Player>) {
        let (state, player) = playing_one(cx);
        player.update(cx, |player, _| {
            player.manual_lease = true;
            player.generation = None;
        });
        state.update(cx, |state, _| {
            for id in songs {
                state.enqueue(song(id), false);
            }
        });
        assert_eq!(carry_out(&state, &player, cx), [songs[0]]);
        (state, player)
    }

    /// `seconds` offline: no page reports, and every Play is answered 2.5 s later as the host
    /// does, by an error page with no media in it (`Failed`) or by none at all (`Timeout`).
    fn offline(
        state: &Entity<ShellState>,
        player: &Entity<Player>,
        seconds: u32,
        answers: bool,
        cx: &mut gpui::TestAppContext,
    ) -> Vec<String> {
        let mut loaded = Vec::new();
        let mut asked = None;
        for second in 0..seconds {
            pass(player, 1, None, cx);
            for command in told(player, cx) {
                if let Command::Play { generation } = command {
                    asked = Some((second, generation));
                }
            }
            if let Some((_, generation)) = asked.take_if(|(at, _)| second >= *at + 3) {
                let event = if answers {
                    Event::PlayOutcome {
                        generation,
                        outcome: Outcome::Failed,
                    }
                } else {
                    Event::Error {
                        code: Code::Timeout,
                        request_id: None,
                    }
                };
                player.update(cx, |player, cx| player.hear(Heard::Event(event), cx));
            }
            loaded.extend(carry_out(state, player, cx));
        }
        loaded
    }

    /// The player stopped on `id`, saying `problem`, and the queue is still there.
    fn kept_on(
        state: &Entity<ShellState>,
        player: &Entity<Player>,
        id: &str,
        problem: StartProblem,
        cx: &mut gpui::TestAppContext,
    ) {
        player.read_with(cx, |player, _| {
            assert_eq!(player.song.as_ref().map(|song| &*song.video_id), Some(id));
            assert_eq!(player.problem.as_deref(), Some(problem.message()));
            assert!(!player.is_loading() && !player.is_playing());
        });
        let current = state.read_with(cx, |state, _| state.current_track().cloned());
        assert_eq!(current.map(|song| song.video_id).as_deref(), Some(id));
    }

    /// The connection is gone, so the next song would fail the same way. Going through them all
    /// loses the listener's place and marks every one of them refused for the session.
    #[gpui::test]
    fn an_offline_queue_stays_on_its_song(cx: &mut gpui::TestAppContext) {
        for answers in [true, false] {
            for repeats in 0..3 {
                let (state, player) = queue_of(&["s0", "s1", "s2"], cx);
                state.update(cx, |state, _| {
                    (0..repeats).for_each(|_| state.cycle_repeat());
                });
                let loaded = offline(&state, &player, 150, answers, cx);
                assert_eq!(loaded, Vec::<String>::new());
                kept_on(&state, &player, "s0", StartProblem::NoPage, cx);
                // Play asks for the same song afresh.
                player.update(cx, |player, cx| player.toggle(cx));
                assert!(player.read_with(cx, |player, _| player.is_loading()));
            }
        }
    }

    /// Whatever keeps song after song from starting, the queue does not run away with it.
    #[gpui::test]
    fn a_queue_where_nothing_starts_stops_on_the_third_song(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1", "s2", "s3", "s4"], cx);
        let mut loaded = Vec::new();
        for _ in 0..150 {
            pass(&player, 1, Some(at("paused", 0.)), cx);
            loaded.extend(carry_out(&state, &player, cx));
        }
        assert_eq!(loaded, ["s1", "s2"]);
        kept_on(&state, &player, "s2", StartProblem::WouldNotPlay, cx);
    }

    /// An early switch to an unrelated recording (or too many substitute versions) is a refusal
    /// just like a timed-out start. It may arrive before any sample from the requested song.
    fn page_refused(player: &Entity<Player>, cx: &mut gpui::TestAppContext) {
        player.update(cx, |player, cx| {
            let generation = player.generation.expect("a current lease");
            player.hear(
                Heard::Event(Event::MovedOn {
                    generation,
                    outcome: Moved::Refused,
                }),
                cx,
            );
        });
    }

    #[gpui::test]
    fn explicit_page_refusals_do_not_drain_the_queue(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1", "s2", "s3"], cx);
        for next in ["s1", "s2"] {
            page_refused(&player, cx);
            assert_eq!(carry_out(&state, &player, cx), [next]);
        }
        page_refused(&player, cx);
        assert!(carry_out(&state, &player, cx).is_empty());
        kept_on(&state, &player, "s2", StartProblem::WouldNotPlay, cx);
    }

    #[gpui::test]
    fn explicit_and_timed_out_refusals_share_the_same_limit(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1", "s2", "s3"], cx);
        page_refused(&player, cx);
        assert_eq!(carry_out(&state, &player, cx), ["s1"]);
        pass(&player, 24, Some(at("paused", 0.)), cx);
        assert_eq!(carry_out(&state, &player, cx), ["s2"]);
        page_refused(&player, cx);
        assert!(carry_out(&state, &player, cx).is_empty());
        kept_on(&state, &player, "s2", StartProblem::WouldNotPlay, cx);
    }

    #[gpui::test]
    fn a_real_start_clears_the_explicit_refusal_count(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1", "s2", "s3", "s4"], cx);
        for _ in 0..2 {
            page_refused(&player, cx);
            assert_eq!(carry_out(&state, &player, cx).len(), 1);
        }
        report(&player, at("playing", 0.5), cx);
        player.update(cx, |player, cx| {
            let generation = player.generation.expect("a current lease");
            player.hear(
                Heard::Event(Event::MovedOn {
                    generation,
                    outcome: Moved::Ended,
                }),
                cx,
            );
        });
        assert_eq!(carry_out(&state, &player, cx), ["s3"]);
        page_refused(&player, cx);
        assert_eq!(carry_out(&state, &player, cx), ["s4"]);
    }

    /// A page may take longer to arrive than a song may take to start.
    #[gpui::test]
    fn a_page_that_takes_long_to_arrive_is_let_play(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1", "s2"], cx);
        assert_eq!(offline(&state, &player, 40, true, cx), Vec::<String>::new());
        assert!(player.read_with(cx, |player, _| player.is_loading()));
        pass(&player, 15, Some(at("paused", 0.)), cx);
        pass(&player, 1, Some(at("playing", 1.)), cx);
        assert_eq!(carry_out(&state, &player, cx), Vec::<String>::new());
        assert!(player.read_with(cx, |player, _| player.is_playing() && !player.is_loading()));
    }

    /// Moving on from an advertisement that will not start is going round it.
    #[gpui::test]
    fn an_advertisement_paused_at_the_start_is_not_moved_past(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        let ad = Progress {
            advertisement: true,
            ..at("paused", 0.)
        };
        pass(&player, 6, Some(ad), cx);
        let generation = player.read_with(cx, |player, _| player.generation).unwrap();
        let failed = Event::PlayOutcome {
            generation,
            outcome: Outcome::Failed,
        };
        player.update(cx, |player, cx| player.hear(Heard::Event(failed), cx));
        pass(&player, 60, Some(ad), cx);
        assert_eq!(carry_out(&state, &player, cx), Vec::<String>::new());
        let mut told = told(&player, cx);
        told.retain(|command| !matches!(command, Command::Play { .. }));
        assert!(
            matches!(told[..], [Command::Load { .. }]),
            "left alone: {told:?}"
        );
        player.read_with(cx, |player, _| {
            let stalled = PlaybackInterruption::Stalled.message(true);
            assert_eq!(player.problem.as_deref(), Some(stalled));
            assert!(!player.is_loading());
        });
        // It is still the page's to play, and nothing was lost by the wait.
        report(
            &player,
            Progress {
                state: "playing",
                ..ad
            },
            cx,
        );
        assert_eq!(
            player.read_with(cx, |player, _| player.problem.clone()),
            None
        );
    }

    /// Pause while the first song loads, then Previous, which plays it from its start.
    #[gpui::test]
    fn previous_after_a_pause_while_loading_is_watched(cx: &mut gpui::TestAppContext) {
        let (_, player) = starting_one(cx);
        pass(&player, 2, None, cx);
        player.update(cx, |player, cx| player.toggle(cx));
        pass(&player, 2, Some(at("paused", 0.)), cx);
        told(&player, cx);
        player.update(cx, |player, cx| player.restart(cx));
        assert!(told(&player, cx).contains(&Command::Play { generation: 1 }));
        pass(&player, 3, Some(at("paused", 0.)), cx);
        hear_outcome(&player, Outcome::Failed, cx);
        pass(&player, 60, Some(at("paused", 0.)), cx);
        assert!(!player.read_with(cx, |player, _| player.is_loading()));
    }

    #[gpui::test]
    fn a_late_answer_for_an_earlier_song_changes_nothing(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        pass(&player, 15, None, cx);
        let old = player.read_with(cx, |player, _| player.generation).unwrap();
        state.update(cx, |state, _| state.move_track(true, false, 0.));
        assert_eq!(carry_out(&state, &player, cx), ["s1"]);
        told(&player, cx);
        for outcome in [Outcome::Failed, Outcome::Blocked] {
            let late = Event::PlayOutcome {
                generation: old,
                outcome,
            };
            player.update(cx, |player, cx| player.hear(Heard::Event(late), cx));
        }
        let before = PlaybackState {
            account_id: None,
            owner: Owner::OfficialWebView,
            generation: old,
            sample_sequence: 9,
        };
        let progress = at("playing", 30.);
        player.update(cx, |player, cx| {
            player.apply(
                Update::Acknowledged {
                    state: before,
                    progress,
                },
                cx,
            )
        });
        player.read_with(cx, |player, _| {
            assert!(player.is_loading() && player.problem.is_none());
        });
        pass(&player, 10, None, cx);
        assert!(!passed_over(&state, cx), "the first song's 20 s are over");
    }

    #[gpui::test]
    fn a_host_lost_during_the_watch_ends_it(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        pass(&player, 6, None, cx);
        player.update(cx, |player, cx| player.hear(Heard::Gone, cx));
        told(&player, cx);
        pass(&player, 60, None, cx);
        assert_eq!(told(&player, cx), []);
        assert!(carry_out(&state, &player, cx).is_empty());
        assert!(!player.read_with(cx, |player, _| player.is_loading()));
    }

    #[gpui::test]
    fn failed_host_spawn_retries_up_to_the_limit_without_playing(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        let queue = state.read_with(cx, |state, _| state.queue());
        // The fixture's program path does not exist, so creation can fail without any child
        // exiting or another Heard::Gone arriving.
        player.update(cx, |player, cx| {
            player.listener_paused = true;
            player.hear(Heard::Gone, cx);
            assert_eq!(player.restarts, 1);
            player.restart_host(cx);
            assert_eq!(player.restarts, 1, "only one restart may be pending");
        });
        told(&player, cx);
        cx.run_until_parked();
        pass(&player, 1, None, cx);
        player.read_with(cx, |player, _| {
            assert!(player.host.is_none());
            assert_eq!(
                player.restarts, 2,
                "a failed spawn has no Gone event to retry it"
            );
            assert!(player.restart_pending);
        });
        pass(&player, 5, None, cx);
        player.read_with(cx, |player, _| {
            assert_eq!(player.restarts, RESTARTS);
            assert!(!player.restart_pending);
            assert!(player.host.is_none());
            assert!(player.generation.is_none());
            assert!(player.listener_paused, "the listener's pause is preserved");
            assert!(!player.is_loading());
            assert_eq!(
                player.problem.as_deref(),
                Some("The playback host could not restart. Restart Goosic.")
            );
        });
        assert!(told(&player, cx).is_empty());
        assert!(carry_out(&state, &player, cx).is_empty());
        state.read_with(cx, |state, _| {
            assert_eq!(state.queue().entries, queue.entries);
            assert_eq!(state.queue().current, queue.current);
        });
    }

    #[gpui::test]
    fn quitting_cancels_a_pending_host_restart(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        player.update(cx, |player, cx| {
            player.hear(Heard::Gone, cx);
            // The app-quit callback sets this before GPUI waits for remaining tasks.
            player.quitting = true;
        });
        cx.run_until_parked();
        pass(&player, 5, None, cx);
        player.read_with(cx, |player, _| {
            assert_eq!(player.restarts, 1);
            assert!(!player.restart_pending);
            assert!(player.host.is_none());
        });
    }

    #[gpui::test]
    fn the_sleep_timer_pauses_a_song_still_loading_for_good(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        pass(&player, 2, None, cx);
        told(&player, cx);
        player.update(cx, |player, cx| player.pause(cx));
        pass(&player, 60, Some(at("paused", 0.)), cx);
        let told = told(&player, cx);
        assert!(!told.iter().any(|c| matches!(c, Command::Play { .. })));
        assert!(carry_out(&state, &player, cx).is_empty());
    }

    /// A song that cannot be brought back leaves the system's controls with nothing to show,
    /// told under the lease the host still knows, and the same when nothing is to play at all.
    #[gpui::test]
    fn the_media_controls_let_go_of_a_song_that_stopped(cx: &mut gpui::TestAppContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        let shown = Shown {
            title: "Afterglow".into(),
            artist: String::new(),
            album: String::new(),
            artwork: None,
            state: Showing::Playing,
            position: 10.,
            duration: 200.,
            next: false,
            previous: false,
            seek: true,
        };
        type Stops = fn(&mut Player, &mut Context<Player>);
        let stops: [Stops; 2] = [
            |player, cx| player.stop("Playback stopped because Goosic lost the player", cx),
            |player, cx| player.quiet(cx),
        ];
        for stop in stops {
            player.update(cx, |player, cx| {
                player.presents = true;
                player.generation = Some(7);
                player.presented = Some((7, Some(shown.clone()), Instant::now()));
                stop(player, cx);
                assert!(player.generation.is_none());
                assert!(matches!(player.presented, Some((7, None, _))));
            });
        }
        // Nothing was shown, so nothing is taken back.
        player.update(cx, |player, cx| {
            player.presented = None;
            player.generation = Some(8);
            player.stop("Goosic could not start playback", cx);
            assert!(player.presented.is_none());
        });
    }

    #[gpui::test]
    fn manual_seek_resets_stall_recovery_and_waits_to_settle(cx: &mut gpui::TestAppContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state, cx));
        player.update(cx, |player, cx| {
            let progress = Progress {
                state: "playing",
                position: 30.,
                duration: 200.,
                advertisement: false,
                buffering: false,
            };
            player.generation = Some(1);
            player.progress = Some(progress);
            let now = Instant::now();
            player.recovery.step(true, false, 30., now);
            assert!(player.recovery.recovering());

            player.seek(120., cx);
            assert!(player.seeking.is_some());
            assert!(!player.recovery.recovering());
            assert!(player.watch.interruption().is_none());

            // Pre-seek samples arriving while the seek settles must not restart stall recovery.
            player.watch_stall(progress, 1, cx);
            assert!(!player.recovery.recovering());
            assert!(player.watch.interruption().is_none());
        });
    }

    /// Where the song was loaded again from, if it was.
    fn loaded_at(told: &[Command]) -> Option<f64> {
        told.iter().rev().find_map(|command| match command {
            Command::Load { start_position, .. } => Some(*start_position),
            _ => None,
        })
    }

    fn near(position: Option<f64>, target: f64) -> bool {
        position.is_some_and(|position| (position - target).abs() < 3.)
    }

    /// The page's renderer died: nothing arrives any more, and the host itself is still there.
    #[gpui::test]
    fn a_page_that_falls_silent_is_loaded_again_where_it_was(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        for second in 0..30 {
            pass(&player, 1, Some(at("playing", f64::from(second))), cx);
        }
        assert_eq!(told(&player, cx), []);
        pass(&player, 25, None, cx);
        let commands = told(&player, cx);
        assert!(
            near(loaded_at(&commands), 29.),
            "25 s of silence went unnoticed: {commands:?}"
        );
        assert!(player.read_with(cx, |player, _| player.is_loading()));
        // The new page is silent too. It is said, and the song is kept.
        pass(&player, 50, None, cx);
        player.read_with(cx, |player, _| {
            assert!(player.problem.is_some() && !player.is_loading() && !player.is_playing());
            assert!(player.song.is_some());
        });
    }

    /// The page died while paused. The host's answer to Play is a timeout.
    #[gpui::test]
    fn play_on_a_page_that_died_while_paused_brings_the_song_back(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        pass(&player, 1, Some(at("playing", 90.)), cx);
        player.update(cx, |player, cx| player.toggle(cx));
        report(&player, at("paused", 90.), cx);
        pass(&player, 60, None, cx);
        told(&player, cx);
        player.update(cx, |player, cx| player.toggle(cx));
        pass(&player, 5, None, cx);
        let timeout = Event::Error {
            code: Code::Timeout,
            request_id: None,
        };
        player.update(cx, |player, cx| player.hear(Heard::Event(timeout), cx));
        pass(&player, 20, None, cx);
        let commands = told(&player, cx);
        assert!(near(loaded_at(&commands), 90.), "{commands:?}");
    }

    /// An advertisement is never seeked or loaded again, which would pass over it. It is only said.
    #[gpui::test]
    fn a_silent_advertisement_is_said_and_never_loaded_again(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        let ad = Progress {
            advertisement: true,
            ..at("playing", 5.)
        };
        pass(&player, 2, Some(ad), cx);
        pass(&player, 60, None, cx);
        let commands = told(&player, cx);
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, Command::Load { .. } | Command::Seek { .. })),
            "{commands:?}"
        );
        assert!(
            player.read_with(cx, |player, _| player.problem.is_some()),
            "a minute of silence went unsaid"
        );
    }

    /// Timers in a hidden, silent page can slow to one a minute, so a paused page may say nothing.
    #[gpui::test]
    fn a_paused_song_may_be_silent_for_as_long_as_it_likes(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        pass(&player, 1, Some(at("playing", 90.)), cx);
        // Paused before the page has confirmed it, and then nothing.
        player.update(cx, |player, cx| player.toggle(cx));
        told(&player, cx);
        pass(&player, 600, None, cx);
        assert_eq!(told(&player, cx), []);
        report(&player, at("paused", 90.), cx);
        pass(&player, 600, None, cx);
        assert_eq!(told(&player, cx), []);
        player.read_with(cx, |player, _| {
            assert!(player.problem.is_none() && player.generation.is_some());
        });
    }

    /// The page went on to a song of its own at the end of the last one. The host reports nothing
    /// more under this lease, and the last sample still says playing.
    #[gpui::test]
    fn a_queue_that_ended_is_not_a_silent_page(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        pass(&player, 1, Some(at("playing", 199.)), cx);
        let ended = Event::MovedOn {
            generation: 1,
            outcome: Moved::Ended,
        };
        player.update(cx, |player, cx| player.hear(Heard::Event(ended), cx));
        pass(&player, 60, None, cx);
        assert_eq!(told(&player, cx), []);
        assert!(player.read_with(cx, |player, _| player.problem.is_none()));
    }

    /// Whatever keeps killing the page, it is loaded again once, and the queue stays where it is.
    #[gpui::test]
    fn a_page_that_keeps_dying_is_loaded_again_only_once(cx: &mut gpui::TestAppContext) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        told(&player, cx);
        for (position, loaded) in [(30., Some(30.)), (40., None)] {
            pass(&player, 2, Some(at("playing", position)), cx);
            pass(&player, 16, None, cx);
            assert_eq!(loaded_at(&told(&player, cx)), loaded);
        }
        pass(&player, 600, None, cx);
        assert_eq!(told(&player, cx), []);
        assert_eq!(carry_out(&state, &player, cx), Vec::<String>::new());
        player.read_with(cx, |player, _| {
            let stalled = PlaybackInterruption::Stalled.message(false);
            assert_eq!(player.problem.as_deref(), Some(stalled));
            assert!(!player.is_playing() && !player.is_loading() && !player.listening);
        });
        // Play is a new wish, from where the song was.
        assert_eq!(loaded_at(&press_play(&player, cx)), Some(40.));
    }

    /// A timeline or lyric seek in the same song is not a new lease or a request to retry playback.
    #[gpui::test]
    fn a_manual_seek_between_page_losses_does_not_grant_another_reload(
        cx: &mut gpui::TestAppContext,
    ) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        told(&player, cx);
        pass(&player, 2, Some(at("playing", 30.)), cx);
        pass(&player, 16, None, cx);
        assert_eq!(loaded_at(&told(&player, cx)), Some(30.));
        pass(&player, 2, Some(at("playing", 31.)), cx);
        let generation = player.read_with(cx, |player, _| player.generation.unwrap());
        player.update(cx, |player, cx| player.seek(80., cx));
        assert_eq!(
            told(&player, cx),
            [Command::Seek {
                generation,
                position: 80.
            }]
        );
        pass(&player, 2, Some(at("playing", 81.)), cx);
        pass(&player, 16, None, cx);
        assert_eq!(
            loaded_at(&told(&player, cx)),
            None,
            "a seek extended this lease's retry budget"
        );
        assert_eq!(carry_out(&state, &player, cx), Vec::<String>::new());
        player.read_with(cx, |player, _| {
            assert_eq!(
                player.problem.as_deref(),
                Some(PlaybackInterruption::Stalled.message(false))
            );
            assert!(!player.is_playing() && !player.is_loading());
        });
        // An explicit Play, unlike a seek, may bring the song back from where it stopped.
        assert_eq!(loaded_at(&press_play(&player, cx)), Some(81.));
    }

    /// Paused from the system's own controls, and the page says nothing more before that is noticed.
    #[gpui::test]
    fn a_song_paused_from_outside_is_not_started_by_its_silence(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        pass(&player, 2, Some(at("playing", 90.)), cx);
        report(&player, at("paused", 90.), cx);
        pass(&player, 600, None, cx);
        assert_eq!(told(&player, cx), []);
        // Nor when the page would not play and that has been said.
        player.update(cx, |player, cx| player.toggle(cx));
        hear_outcome(&player, Outcome::Failed, cx);
        pass(&player, 600, None, cx);
        assert_eq!(told(&player, cx), [Command::Play { generation: 1 }]);
        assert!(player.read_with(cx, |player, _| !player.listening));
    }

    /// The page reports, and the service has not answered yet.
    #[gpui::test]
    fn a_slow_service_is_not_a_silent_page(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        pass(&player, 1, Some(at("playing", 90.)), cx);
        for sequence in 2..60 {
            let sample = Event::Sample {
                generation: 1,
                sequence: std::num::NonZeroU64::new(sequence).unwrap(),
                state: State::Playing,
                position: 90.,
                duration: 200.,
                advertisement: false,
                buffering: false,
                volume: 1.,
                muted: false,
            };
            player.update(cx, |player, cx| player.hear(Heard::Event(sample), cx));
            pass(&player, 1, None, cx);
        }
        assert_eq!(told(&player, cx), []);
    }

    #[gpui::test]
    fn long_buffering_is_not_silence(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        pass(&player, 1, Some(at("playing", 90.)), cx);
        let buffering = Progress {
            buffering: true,
            ..at("playing", 90.)
        };
        pass(&player, 120, Some(buffering), cx);
        assert_eq!(told(&player, cx), []);
    }

    /// Sleep in the narrow window between selecting a track and receiving its lease. The host
    /// may claim that its page started despite the queued pause, but cannot clear the sleep hold.
    #[gpui::test]
    fn sleeping_during_an_inflight_lease_holds_the_granted_page(cx: &mut gpui::TestAppContext) {
        for already_paused in [false, true] {
            let (_, player) = playing_one(cx);
            player.update(cx, |player, cx| {
                player.awaiting_start = true;
                player.leasing = true;
                player.generation = None;
                player.listener_paused = already_paused;
                player.mark_sleep(cx);
                assert!(player.hold.held);
                assert!(player.listener_paused);
                player.hold.woke(player.now());
                assert!(!player.hold.allows_system_play(player.now()));
                player.apply(
                    Update::Granted {
                        request: player.request,
                        generation: 2,
                    },
                    cx,
                );
            });
            assert!(matches!(
                told(&player, cx).as_slice(),
                [
                    Command::Load { generation: 2, .. },
                    Command::Pause { generation: 2 }
                ]
            ));
            report(&player, at("playing", 1.), cx);
            assert!(told(&player, cx).contains(&Command::Pause { generation: 2 }));
            assert!(!player.read_with(cx, |player, _| player.is_playing()));
        }
    }

    #[gpui::test]
    fn explicit_play_while_the_lease_is_pending_releases_the_sleep_hold(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_, player) = playing_one(cx);
        player.update(cx, |player, cx| {
            player.awaiting_start = true;
            player.leasing = true;
            player.generation = None;
            player.mark_sleep(cx);
            player.hold.woke(player.now());
            assert!(player.hold.held);
            player.toggle(cx);
            assert!(!player.hold.held);
            assert!(!player.listener_paused);
            player.apply(
                Update::Granted {
                    request: player.request,
                    generation: 2,
                },
                cx,
            );
        });
        assert!(matches!(
            told(&player, cx).as_slice(),
            [Command::Load { generation: 2, .. }]
        ));
    }

    #[gpui::test]
    fn a_paused_or_sleep_held_queue_ignores_unsolicited_end_and_refusal(
        cx: &mut gpui::TestAppContext,
    ) {
        for (held, already_paused, choose_next) in [
            (false, true, false),
            (true, true, false),
            (true, true, true),
            // The non-Mac wake detector may have armed the hold before pausing the UI.
            (true, false, false),
        ] {
            // An acknowledged terminal sample, the host leaving a heard track, or an early
            // page switch/refusal while the user had paused its start.
            for moved in [None, Some(Moved::Ended), Some(Moved::Refused)] {
                let (state, player) = queue_of(&["s0", "s1"], cx);
                let early = matches!(&moved, Some(Moved::Refused));
                if !early {
                    report(&player, at("playing", 199.), cx);
                }
                player.update(cx, |player, cx| {
                    if already_paused {
                        player.pause(cx);
                    }
                    assert_eq!(player.listener_paused, already_paused);
                    if held {
                        player.mark_sleep(cx);
                        player.hold.woke(player.now());
                    }
                });
                if !early && already_paused {
                    report(&player, at("paused", 199.), cx);
                }
                let current = state.read_with(cx, |state, _| state.queue().current);
                let mut previous_start = player.read_with(cx, |player, _| player.start);
                told(&player, cx);
                if let Some(outcome) = moved {
                    player.update(cx, |player, cx| {
                        let generation = player.generation.unwrap();
                        player.hear(
                            Heard::Event(Event::MovedOn {
                                generation,
                                outcome,
                            }),
                            cx,
                        );
                    });
                } else {
                    report(&player, at("ended", 200.), cx);
                }
                assert!(carry_out(&state, &player, cx).is_empty());
                assert_eq!(
                    state.read_with(cx, |state, _| state.queue().current),
                    current
                );
                player.read_with(cx, |player, _| {
                    assert!(player.listener_paused && !player.is_playing());
                    assert_eq!(player.hold.held, held);
                    assert!(!player.end.handled);
                    assert_eq!(player.song.as_ref().unwrap().video_id, "s0");
                });
                assert!(!told(&player, cx)
                    .iter()
                    .any(|command| matches!(command, Command::Play { .. } | Command::Load { .. })));
                if early {
                    // Probe copies without spending the actual start watch's refusal budget.
                    let mut current_start = player.read_with(cx, |player, _| player.start);
                    for _ in 0..playback::REFUSALS_IN_A_ROW {
                        assert_eq!(
                            current_start.refused_track(),
                            previous_start.refused_track()
                        );
                    }
                }

                if choose_next {
                    // An intentional Next is not an unsolicited end; the new lease may play.
                    state.update(cx, |state, _| state.move_track(true, false, 0.));
                    assert_eq!(carry_out(&state, &player, cx), ["s1"]);
                    assert!(!player.read_with(cx, |player, _| player.hold.held));
                    assert!(told(&player, cx)
                        .iter()
                        .any(|command| matches!(command, Command::Load { .. })));
                } else {
                    // Explicit in-app Play resumes the same granted track (the host reloads its
                    // own stray page when necessary), without advancing the queue.
                    player.update(cx, |player, cx| player.toggle(cx));
                    assert!(!player.read_with(cx, |player, _| player.hold.held));
                    assert_eq!(
                        state.read_with(cx, |state, _| state.queue().current),
                        current
                    );
                    assert!(told(&player, cx)
                        .iter()
                        .any(|command| matches!(command, Command::Play { .. })));
                    if early {
                        // A real refusal after deliberate Play still follows the ordinary policy.
                        page_refused(&player, cx);
                        assert_eq!(carry_out(&state, &player, cx), ["s1"]);
                    }
                }
            }
        }
    }

    #[gpui::test]
    fn pause_sleep_and_toggle_revoke_a_waiting_page_play(cx: &mut gpui::TestAppContext) {
        use goosic_gpui::state::Order;
        use goosic_gpui::web_host::protocol::Reader;
        use goosic_protocol::{
            AccountSummary, AccountsSnapshot, CatalogItem, CatalogItemKind, CatalogPage,
        };
        use goosic_shell_support::navigation::EntityReference;

        for control in 0..5 {
            let (state, player) = playing_one(cx);
            let request_id = state.update(cx, |state, _| {
                let id = "11111111-1111-4111-8111-111111111111";
                state.accounts = Some(AccountsSnapshot {
                    active_account_id: Some(id.into()),
                    epoch: 1,
                    accounts: vec![AccountSummary {
                        id: id.into(),
                        webkit_profile_id: "22222222-2222-4222-8222-222222222222".into(),
                        display_name: "Example".into(),
                        email: None,
                        channel: None,
                        avatar_url: None,
                    }],
                });
                state.hear(Event::Ready {
                    engine: Engine::WKWebView,
                });
                state.take_orders();
                state.play_entity(
                    EntityReference::Playlist("PL1".into()),
                    "Example".into(),
                    false,
                );
                state
                    .take_orders()
                    .into_iter()
                    .find_map(|order| match order {
                        Order::Host(Command::Read {
                            request_id,
                            reader: Reader::Browse { .. },
                            ..
                        }) => Some(request_id),
                        _ => None,
                    })
                    .expect("a delayed page request")
            });
            player.update(cx, |player, cx| match control {
                // The minute timer may fire after the previous song stopped, before a read arrives.
                0 => player.pause(cx),
                // The non-Mac sleep detector calls mark_sleep without pausing a loading page.
                1 => player.mark_sleep(cx),
                2 => {
                    player.progress = Some(at("playing", 5.));
                    player.toggle(cx);
                    assert!(player.listener_paused);
                }
                // Accepted native commands are direct transport now, not a toggle.
                _ => {
                    let pause = control == 3;
                    player.progress = Some(at(if pause { "playing" } else { "paused" }, 5.));
                    player.listener_paused = !pause;
                    player.state.update(cx, |state, _| {
                        state.player = Some(PlaybackState {
                            account_id: state.accounts.as_ref().unwrap().active_account_id.clone(),
                            owner: Owner::OfficialWebView,
                            generation: 1,
                            sample_sequence: 1,
                        });
                    });
                    player.pressed(
                        1,
                        if pause {
                            MediaCommand::Pause {}
                        } else {
                            MediaCommand::Play {}
                        },
                        cx,
                    );
                    assert_eq!(player.listener_paused, pause, "native command was accepted");
                }
            });
            state.update(cx, |state, _| {
                state.hear(Event::Page {
                    request_id,
                    page: Box::new(CatalogPage {
                        tracks: vec![CatalogItem {
                            kind: CatalogItemKind::Song,
                            id: "delayed".into(),
                            title: "Delayed".into(),
                            subtitle: String::new(),
                            artist: None,
                            artist_id: None,
                            album: None,
                            album_id: None,
                            duration: None,
                            thumbnail: None,
                            video_id: Some("delayed".into()),
                            explicit: false,
                            unavailable: false,
                            color: None,
                        }],
                        ..Default::default()
                    }),
                    entries: vec![Some("1".into())],
                    cursor: None,
                });
                assert_eq!(state.rows().len(), 1, "navigation may still finish");
                assert!(state.queue().entries.is_empty());
                assert!(!state
                    .take_orders()
                    .iter()
                    .any(|order| matches!(order, Order::Play(_))));
            });
        }
    }

    /// The computer slept and woke. Nothing may start by itself, also not by being loaded again.
    #[gpui::test]
    fn a_song_held_since_the_computer_slept_is_not_loaded_again(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        pass(&player, 1, Some(at("playing", 90.)), cx);
        player.update(cx, |player, _| {
            player.hold.sleeping(true);
            player.hold.woke(player.now());
        });
        pass(&player, 60, None, cx);
        assert_eq!(told(&player, cx), []);
    }

    /// The page hung for a while. What was said of its advertisement is taken back.
    #[gpui::test]
    fn an_advertisement_that_goes_on_after_a_silence_is_followed(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        let ad = |position| Progress {
            advertisement: true,
            ..at("playing", position)
        };
        pass(&player, 1, Some(ad(5.)), cx);
        pass(&player, 20, None, cx);
        player.read_with(cx, |player, _| {
            assert!(player.problem.is_some() && !player.is_playing());
        });
        report(&player, ad(6.), cx);
        player.read_with(cx, |player, _| {
            assert!(player.problem.is_none() && player.is_playing() && player.listening);
        });
        assert_eq!(told(&player, cx), []);
    }

    /// Stopped by the page, and its process died after that. Play finds it out in the same time.
    #[gpui::test]
    fn play_on_a_stopped_page_that_then_died_loads_the_song_again(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        stopped_by_page(&player, at("paused", 90.), cx);
        player.update(cx, |player, cx| player.toggle(cx));
        pass(&player, 16, None, cx);
        assert!(near(loaded_at(&told(&player, cx)), 90.));
    }

    /// The page paused by itself or from the system's own controls, for long enough to be noticed.
    fn stopped_by_page(player: &Entity<Player>, last: Progress, cx: &mut gpui::TestAppContext) {
        report(player, at("playing", 89.), cx);
        report(player, at("playing", 90.), cx);
        report(player, last, cx);
        player.update(cx, |player, _| {
            // The rule reads the real clock, so its seconds are given to it.
            let now = Instant::now();
            for seconds in [0, 6] {
                let sample = WatchSample {
                    state: last.state,
                    position: last.position,
                    duration: last.duration,
                    is_advertisement: false,
                    listener_paused: false,
                    pause_requested: false,
                };
                player
                    .watch
                    .observe(&sample, now + Duration::from_secs(seconds));
            }
            assert_eq!(
                player.watch.interruption(),
                Some(PlaybackInterruption::StoppedByPage)
            );
        });
        told(player, cx);
    }

    /// Play is pressed, and Rust grants a lease if one was asked for.
    fn press_play(player: &Entity<Player>, cx: &mut gpui::TestAppContext) -> Vec<Command> {
        player.update(cx, |player, cx| {
            player.manual_lease = true;
            player.toggle(cx);
            if player.generation.is_none() {
                assert!(player.leasing, "Play must have asked for the lease");
                let request = player.request;
                let granted = Update::Granted {
                    request,
                    generation: 2,
                };
                player.apply(granted, cx);
            }
        });
        told(player, cx)
    }

    #[gpui::test]
    fn play_after_a_pause_from_outside_goes_on_where_the_song_was(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        stopped_by_page(&player, at("paused", 90.), cx);
        let commands = press_play(&player, cx);
        assert!(
            commands.contains(&Command::Play { generation: 1 }) || near(loaded_at(&commands), 90.),
            "the song starts over: {commands:?}"
        );
    }

    #[gpui::test]
    fn a_pause_from_outside_is_not_called_a_stop(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        stopped_by_page(&player, at("paused", 90.), cx);
        report(&player, at("paused", 90.), cx);
        player.read_with(cx, |player, _| {
            let problem = player.problem.as_deref().expect("said");
            assert!(problem.contains("paused"), "{problem}");
        });
    }

    /// The page still holds the song and will not play it. It is kept, and the next Play loads it.
    #[gpui::test]
    fn a_stopped_song_that_does_not_answer_play_is_kept_with_its_place(
        cx: &mut gpui::TestAppContext,
    ) {
        let (state, player) = queue_of(&["s0", "s1"], cx);
        stopped_by_page(&player, at("paused", 90.), cx);
        player.update(cx, |player, cx| player.toggle(cx));
        assert!(player.read_with(cx, |player, _| player.is_loading()));
        pass(&player, 30, Some(at("paused", 90.)), cx);
        assert_eq!(carry_out(&state, &player, cx), Vec::<String>::new());
        assert!(!passed_over(&state, cx));
        assert_eq!(loaded_at(&told(&player, cx)), None);
        assert!(near(loaded_at(&press_play(&player, cx)), 90.));
        // Nor is it skipped if that does not start either.
        pass(&player, 30, Some(at("paused", 0.)), cx);
        assert!(!passed_over(&state, cx));
        assert!(near(loaded_at(&press_play(&player, cx)), 90.));
    }

    /// Recovery gave up on a song that stalled at 90 s, and the page says it is playing still.
    fn stalled_for_good(player: &Entity<Player>, last: Progress, cx: &mut gpui::TestAppContext) {
        report(player, at("playing", 90.), cx);
        player.update(cx, |player, _| {
            let ago = |seconds| Instant::now() - Duration::from_secs(seconds);
            // A seek, the reload, and the reload's own seek. An advertisement gets none of them.
            for seconds in [50, 40, 30].into_iter().filter(|_| !last.advertisement) {
                player.recovery.step(true, false, 90., ago(seconds));
            }
            player.watch.reset();
            let still = WatchSample {
                state: last.state,
                position: last.position,
                duration: last.duration,
                is_advertisement: last.advertisement,
                listener_paused: false,
                pause_requested: false,
            };
            player.watch.observe(&still, ago(20));
        });
        report(player, last, cx);
        assert!(player.read_with(cx, |player, _| player.stopped()));
        told(player, cx);
    }

    #[gpui::test]
    fn play_after_a_stall_goes_on_where_the_song_was(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        let buffering = Progress {
            buffering: true,
            ..at("playing", 90.)
        };
        stalled_for_good(&player, buffering, cx);
        player.read_with(cx, |player, _| {
            assert!(!player.is_playing() && !player.is_loading());
        });
        assert!(near(loaded_at(&press_play(&player, cx)), 90.));
    }

    /// Going on from the song's place could pass over an advertisement in the middle of it.
    #[gpui::test]
    fn play_after_an_advertisement_was_cut_short_starts_the_song_over(
        cx: &mut gpui::TestAppContext,
    ) {
        let ad = Progress {
            advertisement: true,
            ..at("playing", 5.)
        };
        let (_, player) = playing_one(cx);
        stalled_for_good(&player, ad, cx);
        assert_eq!(loaded_at(&press_play(&player, cx)), Some(0.));

        let (_, player) = playing_one(cx);
        report(&player, at("playing", 90.), cx);
        report(&player, ad, cx);
        player.update(cx, |player, cx| {
            player.hear(Heard::Gone, cx);
            player.profile_open = true;
        });
        assert_eq!(loaded_at(&press_play(&player, cx)), Some(0.));
    }

    /// The sleep timer asks for silence, and Play is what the button would do here.
    #[gpui::test]
    fn the_sleep_timer_does_not_start_a_stalled_song(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        stalled_for_good(&player, at("playing", 90.), cx);
        player.update(cx, |player, cx| player.pause(cx));
        assert_eq!(told(&player, cx), [Command::Pause { generation: 1 }]);
    }

    /// A reloaded page that is slow stands at the start until it has gone back. If it stalls there,
    /// a seek to where it stands would take the place of the one it still has to make.
    #[gpui::test]
    fn a_stall_before_the_song_is_back_does_not_lose_its_place(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        report(&player, at("playing", 90.), cx);
        player.update(cx, |player, cx| {
            player.keep(PlaybackInterruption::Stalled.message(false), cx)
        });
        press_play(&player, cx);
        report(&player, at("playing", 0.6), cx);
        player.update(cx, |player, _| {
            let still = WatchSample {
                state: "playing",
                position: 0.6,
                duration: 200.,
                is_advertisement: false,
                listener_paused: false,
                pause_requested: false,
            };
            player.watch.reset();
            let ago = Instant::now() - Duration::from_secs(20);
            player.watch.observe(&still, ago);
        });
        report(&player, at("playing", 0.6), cx);
        let commands = told(&player, cx);
        assert!(
            matches!(commands[..], [Command::Seek { position, .. }] if position == 90.),
            "{commands:?}"
        );
    }

    /// The page dropped its player in the middle of an advertisement, and with it the word that
    /// there was one.
    #[gpui::test]
    fn play_after_the_page_emptied_itself_in_an_advertisement_starts_the_song_over(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_, player) = playing_one(cx);
        report(&player, at("playing", 90.), cx);
        let ad = Progress {
            advertisement: true,
            ..at("playing", 5.)
        };
        report(&player, ad, cx);
        let emptied = Progress {
            duration: 0.,
            ..at("paused", 0.)
        };
        report(&player, emptied, cx);
        player.update(cx, |player, _| {
            let ago = Instant::now() - Duration::from_secs(6);
            let sample = WatchSample {
                state: "paused",
                position: 0.,
                duration: 0.,
                is_advertisement: false,
                listener_paused: false,
                pause_requested: false,
            };
            player.watch.reset();
            player.watch.observe(
                &WatchSample {
                    state: "playing",
                    position: 5.,
                    ..sample
                },
                ago,
            );
            player.watch.observe(&sample, ago);
        });
        report(&player, emptied, cx);
        assert!(player.read_with(cx, |player, _| player.stopped()));
        told(&player, cx);
        assert_eq!(loaded_at(&press_play(&player, cx)), Some(0.));
    }

    /// Previous on the only song of a queue, after the web host stopped under it.
    #[gpui::test]
    fn previous_on_a_stopped_song_starts_it_over(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        report(&player, at("playing", 90.), cx);
        player.update(cx, |player, cx| {
            player.hear(Heard::Gone, cx);
            player.profile_open = true;
            player.restart(cx);
        });
        told(&player, cx);
        assert_eq!(loaded_at(&press_play(&player, cx)), Some(0.));
    }

    /// A page that emptied its player does not answer Play, and reports no position either.
    #[gpui::test]
    fn play_after_the_page_emptied_itself_goes_on_where_the_song_was(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_, player) = playing_one(cx);
        let emptied = Progress {
            duration: 0.,
            ..at("paused", 0.)
        };
        stopped_by_page(&player, emptied, cx);
        let commands = press_play(&player, cx);
        assert!(
            near(loaded_at(&commands), 90.),
            "the song starts over: {commands:?}"
        );
    }

    #[gpui::test]
    fn play_after_a_failed_recovery_goes_on_where_the_song_was(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        report(&player, at("playing", 90.), cx);
        player.update(cx, |player, cx| {
            player.keep(PlaybackInterruption::Stalled.message(false), cx)
        });
        told(&player, cx);
        let commands = press_play(&player, cx);
        assert!(
            near(loaded_at(&commands), 90.),
            "the song starts over: {commands:?}"
        );
    }

    #[gpui::test]
    fn play_after_the_host_stopped_goes_on_where_the_song_was(cx: &mut gpui::TestAppContext) {
        let (_, player) = playing_one(cx);
        report(&player, at("playing", 90.), cx);
        player.update(cx, |player, cx| {
            player.hear(Heard::Gone, cx);
            // Its replacement has opened the profile.
            player.profile_open = true;
        });
        told(&player, cx);
        let commands = press_play(&player, cx);
        assert!(
            near(loaded_at(&commands), 90.),
            "the song starts over: {commands:?}"
        );
    }

    /// Choosing a song starts it, whether it is another or the one that stopped, and one that had
    /// played through is not taken up in its last second.
    #[gpui::test]
    fn a_chosen_song_and_a_finished_one_start_at_the_beginning(cx: &mut gpui::TestAppContext) {
        for chosen in ["abcdefghijk", "zyxwvutsrqp"] {
            let (_, player) = playing_one(cx);
            report(&player, at("playing", 90.), cx);
            player.update(cx, |player, cx| {
                player.keep(PlaybackInterruption::Stalled.message(false), cx);
                player.manual_lease = true;
                player.play(song(chosen), cx);
                assert!(player.leasing && player.generation.is_none());
                let request = player.request;
                let granted = Update::Granted {
                    request,
                    generation: 2,
                };
                player.apply(granted, cx);
            });
            assert_eq!(loaded_at(&told(&player, cx)), Some(0.), "{chosen}");
        }
        let (_, player) = playing_one(cx);
        report(&player, at("playing", 198.), cx);
        report(&player, at("ended", 200.), cx);
        player.update(cx, |player, cx| {
            player.hear(Heard::Gone, cx);
            player.profile_open = true;
        });
        told(&player, cx);
        assert_eq!(loaded_at(&press_play(&player, cx)), Some(0.));
    }

    #[gpui::test]
    fn a_stale_end_cannot_advance_the_queue_during_a_manual_seek(cx: &mut gpui::TestAppContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        let state = cx.new(|_| ShellState::default());
        let player = cx.new(|cx| Player::new(None, state, cx));
        let sample = |sample_sequence, state, position| Update::Acknowledged {
            state: PlaybackState {
                account_id: None,
                owner: Owner::OfficialWebView,
                generation: 1,
                sample_sequence,
            },
            progress: Progress {
                state,
                position,
                duration: 200.,
                advertisement: false,
                buffering: false,
            },
        };
        player.update(cx, |player, cx| {
            player.generation = Some(1);
            player.apply(sample(1, "playing", 198.), cx);
            assert!(player.end.heard);
            player.seek(30., cx);

            player.apply(sample(2, "playing", 199.), cx);
            player.apply(sample(3, "paused", 199.5), cx);
            player.apply(sample(4, "ended", 200.), cx);
            assert!(player.seeking.is_some());
            assert!(player.end.heard && !player.end.handled);
            assert_eq!(player.position(), 30.);
            assert_eq!(player.place.load(), 30.);

            player.apply(sample(5, "playing", 30.), cx);
            assert!(player.seeking.is_none());
            player.apply(sample(6, "ended", 200.), cx);
            assert!(player.end.handled);
        });
    }

    #[test]
    fn the_media_controls_are_told_only_what_they_cannot_count() {
        let shown = |state, position| Shown {
            title: "Afterglow".into(),
            artist: String::new(),
            album: String::new(),
            artwork: None,
            state,
            position,
            duration: 200.,
            next: true,
            previous: true,
            seek: true,
        };
        let start = shown(Showing::Playing, 10.);
        let after = Duration::from_secs(5);
        let same = |now: &Shown| still_shown(Some(&start), Some(now), after);
        assert!(same(&shown(Showing::Playing, 15.4)));
        assert!(!same(&shown(Showing::Playing, 40.)), "a seek");
        assert!(!same(&shown(Showing::Playing, 10.)), "it stalled");
        assert!(!same(&shown(Showing::Paused, 15.)));
        assert!(!still_shown(Some(&start), None, after));
        assert!(still_shown(None, None, after));
        // Compare the allocation-free check against the old whole-projection equality
        // for changes in every transmitted metadata/control field and invalid clocks.
        let steady = Shown {
            position: 15.4,
            ..start.clone()
        };
        let mut changed = vec![
            Shown {
                title: "Other".into(),
                ..steady.clone()
            },
            Shown {
                artist: "Other".into(),
                ..steady.clone()
            },
            Shown {
                album: "Other".into(),
                ..steady.clone()
            },
            Shown {
                artwork: Some("https://example.test/cover".into()),
                ..steady.clone()
            },
            Shown {
                state: Showing::Paused,
                ..steady.clone()
            },
            Shown {
                duration: 201.,
                ..steady.clone()
            },
            Shown {
                next: false,
                ..steady.clone()
            },
            Shown {
                previous: false,
                ..steady.clone()
            },
            Shown {
                seek: false,
                ..steady.clone()
            },
            Shown {
                position: f64::NAN,
                ..steady.clone()
            },
            Shown {
                duration: f64::NAN,
                ..steady.clone()
            },
            Shown {
                position: f64::INFINITY,
                ..steady.clone()
            },
        ];
        changed.push(steady);
        for now in changed {
            let old = Shown {
                position: now.position,
                ..start.clone()
            } == now
                && media::position_still_shown(start.position, true, after, now.position);
            assert_eq!(same(&now), old, "{now:?}");
        }
    }
}

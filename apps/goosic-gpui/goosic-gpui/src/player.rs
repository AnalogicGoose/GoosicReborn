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
use goosic_shell_support::playback::{EndGuard, PendingSeek, StartWatchAction};
use goosic_shell_support::{bridge, playback, ServiceClient};
use gpui::{Context, Entity, SharedString};

use crate::web_host::protocol::{Code, Command, Event, Moved, Outcome, State};
use crate::web_host::{Heard, WebHost};

/// How long after the last change of volume it is stored: a drag is one change.
const VOLUME_SETTLES: Duration = Duration::from_millis(400);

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
    pub fn playing(&self) -> bool {
        self.state == "playing"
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
}

pub struct Player {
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
    awaiting_start: bool,
    listener_paused: bool,
    /// The gain the listener asked for; the slider works in positions.
    gain: f64,
    muted: bool,
    volume_changes: u64,
    /// The stored volume has been taken up, or the listener chose one before it came.
    volume_known: bool,
    /// Where a seek is going, shown until the page's own clock agrees.
    seeking: Option<PendingSeek>,
    end: EndGuard,
    pub song: Option<Track>,
    pub progress: Option<Progress>,
    /// Why nothing is playing, for the player bar to say.
    pub problem: Option<SharedString>,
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
        let host = WebHost::spawn(heard).ok();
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
            leasing: false,
            awaiting_start: false,
            listener_paused: false,
            gain: 1.,
            muted: false,
            volume_changes: 0,
            volume_known: false,
            seeking: None,
            end: EndGuard::default(),
            song: None,
            progress: None,
        }
    }

    /// Asks Rust for the lease at the generation it reports. Nothing loads until it is granted.
    pub fn play(&mut self, song: Track, cx: &mut Context<Self>) {
        let (Some(client), true) = (self.client.clone(), self.host.is_some()) else {
            self.stop("Playback is not available", cx);
            return;
        };
        // The old song stops now, not when the new one loads: if the claim is refused, nothing
        // else would ever stop it.
        if let Some(generation) = self.generation {
            self.send(Command::Pause { generation });
        }
        self.advertising(false, cx);
        self.seeking = None;
        self.end.begin();
        self.request += 1;
        let request = self.request;
        self.song = Some(song);
        self.progress = None;
        self.problem = None;
        self.generation = None;
        self.listener_paused = false;
        self.awaiting_start = true;
        cx.notify();

        self.take_lease(client);
        self.watch_start(request, cx);
    }

    /// Gives back the lease the last song had, if any, and claims the next. One exchange runs at a
    /// time: two would each act on a generation the other had moved on. A song chosen meanwhile
    /// takes its own turn when the answer arrives.
    fn take_lease(&mut self, client: Arc<ServiceClient>) {
        if std::mem::replace(&mut self.leasing, true) {
            return;
        }
        let request = self.request;
        let updates = self.updates.clone();
        let refuse = {
            let updates = updates.clone();
            move || {
                let _ = updates.unbounded_send(Update::Refused { request });
            }
        };
        let claimer = client.clone();
        let claim = move |current: PlaybackState| {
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

    /// A page that loads and never plays is asked once, then given up on, so "loading" can never
    /// become a permanent spinner.
    fn watch_start(&self, request: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let mut nudged = false;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let watching = this.update(cx, |player, cx| {
                    if player.request != request {
                        return false;
                    }
                    match playback::start_watch(
                        started.elapsed().as_secs_f64(),
                        !player.awaiting_start,
                        player.listener_paused,
                        nudged,
                    ) {
                        StartWatchAction::Wait => true,
                        StartWatchAction::Nudge => {
                            nudged = true;
                            if let Some(generation) = player.generation {
                                player.send(Command::Play { generation });
                            }
                            true
                        }
                        StartWatchAction::GiveUp => {
                            player.refused(cx);
                            false
                        }
                        StartWatchAction::Done => false,
                    }
                });
                if !watching.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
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
        self.state.update(cx, |state, cx| {
            state.move_track(true, true, 0.);
            cx.notify();
        });
        cx.notify();
    }

    /// The queue asks this before any change of song.
    fn advertising(&self, advertisement: bool, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, _| state.advertisement = advertisement);
    }

    pub fn can_toggle(&self) -> bool {
        self.generation.is_some()
    }

    pub fn is_playing(&self) -> bool {
        !self.listener_paused && self.progress.is_some_and(|progress| progress.playing())
    }

    pub fn is_loading(&self) -> bool {
        playback::shows_loading(
            self.awaiting_start,
            self.progress.is_some_and(|progress| progress.buffering),
            self.listener_paused,
        )
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        let Some(generation) = self.generation else {
            return;
        };
        let pause = self.is_playing() || self.is_loading();
        self.listener_paused = pause;
        self.send(if pause {
            Command::Pause { generation }
        } else {
            Command::Play { generation }
        });
        cx.notify();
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
        self.seeking = Some(PendingSeek {
            position,
            requested_at: Instant::now(),
        });
        cx.notify();
    }

    /// Previous, once a song is past its first seconds.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.seek(0., cx);
        if let (Some(generation), true) = (self.generation, self.listener_paused) {
            self.listener_paused = false;
            self.send(Command::Play { generation });
        }
    }

    /// The sleep timer's "end of this song".
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if self.is_playing() || self.is_loading() {
            self.toggle(cx);
        }
    }

    pub fn volume_position(&self) -> f64 {
        playback::volume_position(self.heard_gain())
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
        if let Some(host) = &mut self.host {
            host.send(&command);
        }
    }

    /// Loads the song under the granted lease, once there is both a lease and an open profile.
    /// The two arrive in either order.
    fn load(&mut self) {
        let (Some(song), Some(generation)) = (&self.song, self.generation) else {
            return;
        };
        let load = Command::Load {
            generation,
            video_id: song.video_id.clone(),
            start_position: 0.,
            volume: self.heard_gain(),
            title: Some(song.title.clone()),
        };
        self.send(load);
        if self.listener_paused {
            self.send(Command::Pause { generation });
        }
    }

    fn stop(&mut self, problem: &'static str, cx: &mut Context<Self>) {
        self.generation = None;
        self.awaiting_start = false;
        self.progress = None;
        self.seeking = None;
        self.problem = Some(problem.into());
        self.advertising(false, cx);
        cx.notify();
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        if let Update::Granted { request, .. } | Update::Refused { request } = &update {
            self.leasing = false;
            if *request != self.request {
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
            Update::Refused { request } if request == self.request => {
                self.stop("Goosic could not start playback", cx);
            }
            Update::Acknowledged { state, progress } => {
                if Some(state.generation) != self.generation {
                    return;
                }
                let generation = state.generation;
                let current = self
                    .state
                    .update(cx, |shell, cx| {
                        cx.notify();
                        shell.report_playback(state)
                    })
                    .unwrap_or(false);
                if !current {
                    return;
                }
                if progress.playing() {
                    self.awaiting_start = false;
                    self.problem = None;
                }
                if let Some(seek) = &self.seeking {
                    let waited = seek.requested_at.elapsed().as_secs_f64();
                    if playback::settle_seek(progress.position, seek.position, waited).settled {
                        self.seeking = None;
                    }
                }
                self.progress = Some(progress);
                self.advertising(progress.advertisement, cx);
                let verdict = self.end.observe(
                    true,
                    progress.advertisement,
                    progress.state,
                    progress.position,
                    progress.duration,
                    self.listener_paused,
                );
                if verdict.resume {
                    self.send(Command::Play { generation });
                }
                if verdict.advance {
                    self.ended(cx);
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

    fn hear(&mut self, heard: Heard, cx: &mut Context<Self>) {
        let event = match heard {
            Heard::Event(event) => event,
            Heard::Gone => {
                self.host = None;
                self.profile_open = false;
                self.release();
                self.stop("The playback host stopped", cx);
                return;
            }
        };
        match event {
            Event::Ready { .. } => {
                self.send(Command::Open {
                    webkit_profile_id: bridge::GUEST_PROFILE_ID.to_string(),
                });
                self.profile_open = true;
                self.load();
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
            Event::PlayOutcome {
                generation,
                outcome: Outcome::Blocked | Outcome::Failed,
            } if Some(generation) == self.generation => {
                self.awaiting_start = false;
                self.problem = Some("The official player would not play this song".into());
                cx.notify();
            }
            Event::MovedOn {
                generation,
                outcome,
            } if Some(generation) == self.generation => match outcome {
                Moved::Ended if self.end.page_ended(true) => self.ended(cx),
                Moved::Refused => self.refused(cx),
                Moved::Ended => {}
            },
            Event::Error {
                code: Code::NoProfile | Code::Timeout,
                request_id: None,
            } if self.awaiting_start => {
                self.stop("The official player could not open", cx);
            }
            _ => {}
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

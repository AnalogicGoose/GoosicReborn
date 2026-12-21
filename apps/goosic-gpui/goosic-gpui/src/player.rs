//! Carries one song from a request to sound: claim the lease from Rust, give the web host the
//! granted generation, report every sample back, and show only what Rust acknowledged.
//!
//! It decides nothing. `goosic-core` says whether a claim or a sample stands; the web host says
//! what the official page is doing. A sample Rust refuses pauses the page, because sound outside
//! the lease is the one thing no shell may make.
//!
//! TODO(contract C2): choosing a song belongs to `ShellState`'s queue, whose providers still
//! refuse. Until they are connected the only way in is [`Player::play`] from the development
//! switch `GOOSIC_DEMO_SONG`.

use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc;
use futures::StreamExt;
use goosic_gpui::state::ShellState;
use goosic_protocol::{Owner, PlaybackState, RequestPayload};
use goosic_shell_support::{bridge, playback, ServiceClient};
use gpui::{Context, Entity, SharedString};

use crate::web_host::protocol::{Code, Command, Event, Outcome, State};
use crate::web_host::{Heard, WebHost};

/// The song asked for.
#[derive(Clone)]
pub struct Song {
    pub video_id: String,
    pub title: SharedString,
    pub subtitle: SharedString,
    pub thumbnail: Option<String>,
}

/// What the page last reported, once Rust has accepted it.
#[derive(Clone, Copy)]
pub struct Progress {
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub advertisement: bool,
    pub buffering: bool,
    volume: f64,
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
    awaiting_start: bool,
    listener_paused: bool,
    /// The gain the listener asked for; the slider works in positions.
    gain: f64,
    pub song: Option<Song>,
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
            awaiting_start: false,
            listener_paused: false,
            gain: 1.,
            song: None,
            progress: None,
        }
    }

    /// Asks Rust for the lease at the generation it reports. Nothing loads until it is granted.
    pub fn play(&mut self, song: Song, cx: &mut Context<Self>) {
        let (Some(client), true) = (self.client.clone(), self.host.is_some()) else {
            self.stop("Playback is not available", cx);
            return;
        };
        // The old song stops now, not when the new one loads: if the claim is refused, nothing
        // else would ever stop it.
        if let Some(generation) = self.generation {
            self.send(Command::Pause { generation });
        }
        self.request += 1;
        let request = self.request;
        self.song = Some(song);
        self.progress = None;
        self.problem = None;
        self.generation = None;
        self.listener_paused = false;
        self.awaiting_start = true;
        cx.notify();

        let updates = self.updates.clone();
        let claimer = client.clone();
        client.send("state.get", RequestPayload::default(), move |answer| {
            let Some(current) = lease(answer.ok()) else {
                let _ = updates.unbounded_send(Update::Refused { request });
                return;
            };
            let claim = RequestPayload {
                owner: Some(Owner::OfficialWebView),
                generation: Some(current.generation),
                ..Default::default()
            };
            claimer.send("playback.claim", claim, move |answer| {
                let update = match lease(answer.ok()) {
                    Some(state) if state.owner == Owner::OfficialWebView => Update::Granted {
                        request,
                        generation: state.generation,
                    },
                    _ => Update::Refused { request },
                };
                let _ = updates.unbounded_send(update);
            });
        });

        // The start watch's limit, so "loading" can never become a permanent spinner.
        let limit = Duration::from_secs_f64(playback::START_GIVE_UP_AFTER_SECONDS);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(limit).await;
            let _ = this.update(cx, |player, cx| {
                if player.request == request && player.awaiting_start {
                    player.awaiting_start = false;
                    player.problem = Some("The official player did not start".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn can_toggle(&self) -> bool {
        self.generation.is_some()
    }

    pub fn is_playing(&self) -> bool {
        !self.listener_paused && self.progress.is_some_and(|progress| progress.playing)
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

    pub fn volume_position(&self) -> f64 {
        playback::volume_position(self.gain)
    }

    pub fn set_volume_position(&mut self, position: f64, cx: &mut Context<Self>) {
        self.gain = playback::volume_gain(position);
        if let Some(generation) = self.generation {
            self.send(Command::Volume {
                generation,
                volume: self.gain,
            });
        }
        cx.notify();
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
            // TODO(contract C1): the host refuses any other opening volume until its volume
            // bootstrap lands, so the listener's follows the first sample.
            volume: 1.,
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
        self.problem = Some(problem.into());
        cx.notify();
    }

    fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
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
                if self.progress.is_none() && progress.volume != self.gain {
                    self.send(Command::Volume {
                        generation,
                        volume: self.gain,
                    });
                }
                if progress.playing {
                    self.awaiting_start = false;
                    self.problem = None;
                }
                self.progress = Some(progress);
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
                volume,
                ..
            } => {
                let Some(client) = &self.client else { return };
                let progress = Progress {
                    playing: matches!(state, State::Playing),
                    position,
                    duration,
                    advertisement,
                    buffering,
                    volume,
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

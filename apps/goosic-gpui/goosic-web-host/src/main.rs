//! goosic-web-host: the hidden official web view, written once for every system.
//!
//! It grows into the one process that holds a web engine (official playback, sign-in and the
//! personal catalog); its protocol is contract C1, docs/WEB_HOST_PROTOCOL.md, owned by Codex.
//!
//! The shell starts this program as a private child, as it starts `goosic-service`, and talks
//! to it with one JSON object per line: commands on stdin, events on stdout. Diagnostics go to
//! stderr. The helper never talks to `goosic-service` and decides nothing about the lease: the
//! shell claims the lease from Rust first, then tells the helper which generation to stamp on
//! the load, and reports each sample the helper accepts back to Rust itself.
//!
//! What the helper owns is everything that has to behave the same on every system: the load,
//! the shared observer, the shared validation of every bridge message, and asking the page to
//! play until it is heard playing. `wry` puts that on WKWebView (macOS), WebView2 (Windows) and
//! WebKitGTK (Linux), and `tao` runs each system's event loop, GTK's included, so the shell
//! never needs to host a web engine itself.

mod input;
mod login;
mod navigation;
mod play;
mod profile;
mod storage;
use goosic_web_host::protocol::Outcome;
use std::io::Write;
use std::time::Instant;

use goosic_shell_support::{bridge, official_seek::OfficialSeek};
use goosic_web_host::protocol::{Code, Command, Engine, Event as Report, Rejection, State};
use profile::Profile;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;

// Remove when the scaffold client migrates to C1. Only its guest load is accepted.
#[derive(serde::Deserialize)]
#[serde(tag = "command", deny_unknown_fields)]
enum Spike {
    #[serde(rename = "load", rename_all = "camelCase")]
    Load { video_id: String, generation: u64 },
}

fn error(code: Code) {
    report(&Report::Error {
        code,
        request_id: None,
    });
}

enum UserEvent {
    Login(login::Reply),
    PlayResult(uuid::Uuid, Outcome),
    SeekFailed(String),
    NavigationRefused(String),
    Load {
        video_id: String,
        generation: u64,
        start_position: f64,
        volume: Option<f64>,
    },
    Command(Command),
    StdinClosed,
    Invalid,
    /// A message from the page, with the URL of the document that sent it.
    Bridge {
        url: String,
        body: String,
    },
}

fn report(report: &Report) {
    let mut out = std::io::stdout().lock();
    if let Ok(line) = serde_json::to_string(report) {
        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
            // A renderer without a client must never keep playing.
            std::process::exit(1);
        }
    }
}

const ENGINE: Engine = if cfg!(target_os = "macos") {
    Engine::WKWebView
} else if cfg!(target_os = "windows") {
    Engine::WebView2
} else {
    Engine::WebKitGTK
};

/// The current load: its identity, and the checks every bridge message has to pass.
struct Load {
    listener: Option<play::Pending>,
    seek: OfficialSeek,
    token: String,
    generation: u64,
    video_id: String,
    last_page_sequence: u64,
    heard_playing: bool,
    play_requests: u32,
}

/// The lease-wide sample sequence. It survives a new load within the same generation.
struct Lease {
    generation: u64,
    sequence: u64,
}

fn main() {
    #[cfg(not(target_os = "macos"))]
    if let Some(base) = dirs::data_local_dir() {
        if storage::sweep(&base).is_err() {
            eprintln!("goosic-web-host: staged profile cleanup unavailable");
        }
    }
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        // No Dock icon and no menu: this is part of Goosic, not an app of its own.
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Prohibited);
    }
    let proxy = event_loop.create_proxy();
    spawn_stdin_reader(proxy.clone());

    // A window the web view can live in, never shown. WebKit and WebView2 keep playing media in
    // a hidden window; the Mac shell's one-pixel trick is for a view inside the app's own window.
    let window = WindowBuilder::new()
        .with_title("Goosic playback")
        .with_visible(false)
        .build(&event_loop)
        .expect("the playback window");

    let mut web_view: Option<wry::WebView> = None;
    let mut load: Option<Load> = None;
    let mut lease: Option<Lease> = None;

    let mut profile: Option<Profile> = None;
    let mut session: Option<login::Session> = None;
    event_loop.run(move |event, target, control_flow| {
        *control_flow = wake(&load, &session);
        match event {
            Event::NewEvents(StartCause::Init) => report(&Report::Ready { engine: ENGINE }),
            Event::UserEvent(UserEvent::StdinClosed)
            | Event::UserEvent(UserEvent::Command(Command::Quit {})) => {
                session = None;
                web_view = None;
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::PlayResult(id, outcome)) => {
                if let Some(current) = load.as_mut() {
                    if current
                        .listener
                        .take_if(|pending| pending.matches(id))
                        .is_some()
                    {
                        report(&Report::PlayOutcome {
                            generation: current.generation,
                            outcome,
                        });
                    }
                }
            }
            Event::WindowEvent { window_id, event: tao::event::WindowEvent::CloseRequested, .. }
                if session.as_ref().is_some_and(|s| s.owns(window_id)) => login::Session::finish(&mut session, None, false),
            Event::UserEvent(UserEvent::Login(reply)) => login::Session::receive(&mut session, reply),
            Event::MainEventsCleared => {
                login::Session::tick(&mut session, &proxy);
                if let (Some(view), Some(current)) = (&web_view, &mut load) {
                    if let Some(pending) = &mut current.listener {
                        let now = Instant::now();
                        if let Some((id, script)) = pending.read(now) {
                            let sender = proxy.clone();
                            if view
                                .evaluate_script_with_callback(&script, move |raw| {
                                    let _ = sender
                                        .send_event(UserEvent::PlayResult(id, play::decode(&raw)));
                                })
                                .is_err()
                            {
                                current.listener = None;
                                error(Code::Unavailable);
                                return;
                            }
                        } else if now >= pending.deadline {
                            current.listener = None;
                            error(Code::Timeout);
                            return;
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::NavigationRefused(token)) => {
                if load.as_ref().is_some_and(|l| l.token == token) {
                    web_view = None;
                    load = None;
                    report(&Report::NavigationRefused {
                        surface: goosic_web_host::protocol::Surface::Playback,
                    });
                }
            }
            Event::UserEvent(UserEvent::SeekFailed(token)) => {
                if load.as_ref().is_some_and(|l| l.token == token) {
                    error(Code::Unavailable);
                }
            }
            Event::UserEvent(UserEvent::Invalid) => error(Code::InvalidCommand),
            Event::UserEvent(UserEvent::Command(Command::Open { webkit_profile_id })) => {
                let Ok(id) = uuid::Uuid::parse_str(&webkit_profile_id) else {
                    error(Code::InvalidCommand);
                    return;
                };
                if let Some(active) = &profile {
                    if active.id != id {
                        error(Code::InvalidCommand);
                    }
                    return;
                }
                profile = Profile::open(id);
                if profile.is_none() {
                    error(Code::Unavailable);
                }
            }
            Event::UserEvent(UserEvent::Command(command)) if profile.is_none() => {
                let request_id = match command {
                    Command::Begin { request_id }
                    | Command::Commit { request_id }
                    | Command::Cancel { request_id }
                    | Command::Read { request_id, .. } => Some(request_id),
                    _ => None,
                };
                report(&Report::Error {
                    code: Code::NoProfile,
                    request_id,
                });
            }
            Event::UserEvent(UserEvent::Command(Command::Close { webkit_profile_id })) => {
                if !profile
                    .as_ref()
                    .is_some_and(|p| p.id.to_string() == webkit_profile_id)
                {
                    error(Code::NoProfile);
                    return;
                }
                web_view = None;
                load = None;
                login::Session::finish(&mut session, None, false);
                profile = None;
            }
            Event::UserEvent(UserEvent::Command(Command::Begin { request_id })) =>
                login::Session::begin(&mut session, request_id, target, &proxy),
            Event::UserEvent(UserEvent::Command(Command::Commit { request_id })) =>
                login::Session::finish(&mut session, Some(request_id), true),
            Event::UserEvent(UserEvent::Command(Command::Cancel { request_id })) =>
                login::Session::finish(&mut session, Some(request_id), false),
            Event::UserEvent(UserEvent::Command(Command::Read { request_id, .. })) => {
                // TODO(contract C1): private reads need an account-scoped reader.
                report(&Report::Error {
                    code: Code::Unavailable,
                    request_id: Some(request_id),
                });
            }
            Event::UserEvent(UserEvent::Load {
                video_id,
                generation,
                start_position,
                volume,
            }) => {
                let Some(active) = profile.as_mut() else {
                    error(Code::NoProfile);
                    return;
                };
                // A spike load is guest-only even if its preceding open was refused.
                if volume.is_none() && active.id != bridge::GUEST_PROFILE_ID {
                    error(Code::InvalidCommand);
                    return;
                }
                if lease.as_ref().is_some_and(|l| generation < l.generation) {
                    report(&Report::Rejected {
                        reason: Rejection::StaleGeneration,
                    });
                    return;
                }
                // The previous document, and its observer, go with the old web view.
                web_view = None;
                load = None;
                if lease.as_ref().map(|lease| lease.generation) != Some(generation) {
                    lease = Some(Lease {
                        generation,
                        sequence: 0,
                    });
                }
                let token = uuid::Uuid::new_v4().to_string();
                let observer = bridge::observer_script_for(
                    &token,
                    generation,
                    &video_id,
                    bridge::ObserverTarget::Wry,
                );
                // Wry installs initialisation scripts on subsequent navigations too.
                // Never initialise the bridge in a subframe or on a different origin.
                let observer = format!(
                    "if (window === window.top && location.origin === 'https://{}') {{\n{observer}\n}}",
                    bridge::ALLOWED_HOST
                );
                // The spike has no volume preference. Do not override the page's
                // saved level until the shell supplies a C1 gain.
                let observer = match volume {
                    Some(gain) => format!("{}\n{observer}", bridge::volume_bootstrap(gain, false)),
                    None => observer,
                };
                match build_web_view(active, &window, &video_id, &observer, token.clone(), proxy.clone()) {
                    Ok(view) => web_view = Some(view),
                    Err(_) => {
                        error(Code::Unavailable);
                        return;
                    }
                }
                load = Some(Load {
                    listener: None,
                    seek: OfficialSeek::new(start_position),
                    token,
                    generation,
                    video_id,
                    last_page_sequence: 0,
                    heard_playing: false,
                    play_requests: 0,
                });
            }
            Event::UserEvent(UserEvent::Command(command)) => {
                let (Some(view), Some(current)) = (&web_view, &mut load) else {
                    report(&Report::Rejected {
                        reason: Rejection::StaleGeneration,
                    });
                    return;
                };
                let is_play = matches!(command, Command::Play { .. });
                let script = match command {
                    Command::Play { generation } if generation == current.generation => {
                        current.play_requests = bridge::PLAY_ATTEMPTS;
                        let pending = play::Pending::new(Instant::now());
                        let script = pending.script();
                        current.listener = Some(pending);
                        script
                    }
                    Command::Pause { generation } if generation == current.generation => {
                        current.play_requests = bridge::PLAY_ATTEMPTS;
                        current.listener = None;
                        bridge::PAUSE_SCRIPT.into()
                    }
                    Command::Volume { generation, volume } if generation == current.generation => {
                        format!("window.goosicSetVolumePreference?.({volume}, false);")
                    }
                    Command::Seek {
                        generation,
                        position,
                    } if generation == current.generation => {
                        if let Some(script) = current.seek.request(&current.video_id, position) {
                            seek(view, &script, &current.token, proxy.clone());
                        } else {
                            error(Code::Unavailable);
                        }
                        return;
                    }
                    _ => {
                        report(&Report::Rejected {
                            reason: Rejection::StaleGeneration,
                        });
                        return;
                    }
                };
                if view.evaluate_script(&script).is_err() {
                    if is_play {
                        current.listener = None;
                    }
                    error(Code::Unavailable);
                }
            }
            Event::UserEvent(UserEvent::Bridge { url, body }) => {
                let (Some(current), Some(lease)) = (load.as_mut(), lease.as_mut()) else {
                    return;
                };
                match accept(current, &url, &body) {
                    Ok(event) => {
                        if let (Some(view), Some(script)) =
                            (&web_view, current.seek.observe(&event))
                        {
                            seek(view, &script, &current.token, proxy.clone());
                        }
                        // Ask the page to play until it is heard playing, as the Mac host does
                        // after a load. An advertisement plays too: it is reported, never skipped.
                        if !current.heard_playing
                            && event.state == "paused"
                            && current.play_requests < bridge::PLAY_ATTEMPTS
                        {
                            current.play_requests += 1;
                            if let Some(view) = &web_view {
                                let _ = view.evaluate_script(&bridge::play_script(false));
                            }
                        }
                        let Some(sequence) = lease
                            .sequence
                            .checked_add(1)
                            .and_then(std::num::NonZeroU64::new)
                        else {
                            web_view = None;
                            *control_flow = ControlFlow::Exit;
                            return;
                        };
                        lease.sequence = sequence.get();
                        report(&Report::Sample {
                            generation: lease.generation,
                            sequence,
                            state: match event.state.as_str() {
                                "playing" => State::Playing,
                                "paused" => State::Paused,
                                "ended" => State::Ended,
                                _ => return,
                            },
                            buffering: event.buffering.unwrap_or(false),
                            volume: event.volume,
                            muted: event.muted,
                            position: event.current_time,
                            duration: event.duration,
                            advertisement: event.is_advertisement,
                        });
                    }
                    Err(_) => report(&Report::Rejected {
                        reason: Rejection::InvalidSample,
                    }),
                }
            }
            _ => {}
        }
        if !matches!(*control_flow, ControlFlow::ExitWithCode(_)) {
            *control_flow = wake(&load, &session);
        }
    });
}

fn wake(load: &Option<Load>, session: &Option<login::Session>) -> ControlFlow {
    let play = load
        .as_ref()
        .and_then(|l| l.listener.as_ref())
        .map(|p| p.deadline);
    play.into_iter()
        .chain(session.as_ref().map(login::Session::wake))
        .min()
        .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
}

/// The same two checks the native hosts make, in the same order: where the message came from,
/// then the shared validation against this load.
fn accept(load: &mut Load, url: &str, body: &str) -> Result<bridge::BridgeEvent, String> {
    if !goosic_shell_support::login::is_exact_completion_origin(url) {
        return Err("it did not come from the official page".into());
    }
    let event = bridge::parse_event(body.as_bytes()).ok_or("an invalid bridge message")?;
    // Shared rejection details can contain page-supplied identifiers.
    if bridge::rejection_reason(
        &event,
        Some(&load.token),
        Some(load.generation),
        Some(&load.video_id),
        load.last_page_sequence,
    )
    .is_some()
        || !matches!(event.state.as_str(), "paused" | "playing" | "ended")
    {
        return Err("invalid sample".into());
    }
    load.last_page_sequence = event.sequence;
    if event.state == "playing" {
        load.heard_playing = true;
    }
    Ok(event)
}

// A callback can arrive after a new document starts in the same generation.
// Keep the load identity inside the process and discard the raw page result.
fn seek(view: &wry::WebView, script: &str, token: &str, proxy: EventLoopProxy<UserEvent>) {
    let token = token.to_owned();
    if view
        .evaluate_script_with_callback(script, move |result| {
            if result != "true" {
                let _ = proxy.send_event(UserEvent::SeekFailed(token.clone()));
            }
        })
        .is_err()
    {
        error(Code::Unavailable);
    }
}

fn build_web_view(
    profile: &mut Profile,
    window: &tao::window::Window,
    video_id: &str,
    observer: &str,
    token: String,
    proxy: EventLoopProxy<UserEvent>,
) -> wry::Result<wry::WebView> {
    let url = format!("https://{}/watch?v={video_id}", bridge::ALLOWED_HOST);
    let sender = proxy.clone();
    let refused = move || {
        let _ = sender.send_event(UserEvent::NavigationRefused(token.clone()));
    };
    let builder = profile
        .builder()
        .with_autoplay(true)
        .with_initialization_script_for_main_only(observer, true)
        .with_ipc_handler(move |request| {
            let _ = proxy.send_event(UserEvent::Bridge {
                url: request.uri().to_string(),
                body: request.into_body(),
            });
        });

    #[cfg(any(target_os = "macos", windows))]
    let builder = navigation::protect(builder, refused);

    #[cfg(target_os = "macos")]
    let builder = {
        builder
            // WKWebView's own agent names no browser, and YouTube Music then serves a page with
            // no player. The Mac host appends the Safari suffix; `wry` can only replace the
            // whole agent, so this is WKWebView's default with that suffix.
            .with_user_agent(format!(
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 \
                 (KHTML, like Gecko) {}",
                bridge::SAFARI_USER_AGENT_SUFFIX
            ))
    };

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let builder = builder.with_user_agent(linux_user_agent());

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        // Wayland has no window handle to parent to; GTK's own container works on both.
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("tao's GTK container");
        let view = builder.build_gtk(vbox)?;
        navigation::protect(&view, bridge::allows_player_document, refused);
        view.load_url(&url)?;
        Ok(view)
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    builder.with_url(url).build(window)
}

fn spawn_stdin_reader(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        while let Ok(Some(bytes)) = input::frame(&mut stdin) {
            let event = match serde_json::from_slice::<Command>(&bytes) {
                Ok(Command::Load {
                    video_id,
                    generation,
                    start_position,
                    volume,
                }) => UserEvent::Load {
                    video_id,
                    generation,
                    start_position,
                    volume: Some(volume),
                },
                Ok(command) => UserEvent::Command(command),
                Err(_) => match serde_json::from_slice::<Spike>(&bytes) {
                    Ok(Spike::Load {
                        video_id,
                        generation,
                    }) if bridge::is_valid_video_id(&video_id) => {
                        let _ = proxy.send_event(UserEvent::Command(Command::Open {
                            webkit_profile_id: bridge::GUEST_PROFILE_ID.to_string(),
                        }));
                        UserEvent::Load {
                            video_id,
                            generation,
                            start_position: 0.0,
                            volume: None,
                        }
                    }
                    _ => UserEvent::Invalid,
                },
            };
            if proxy.send_event(event).is_err() {
                return;
            }
        }
        let _ = proxy.send_event(UserEvent::StdinClosed);
    });
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn linux_user_agent() -> String {
    format!(
        // The GTK shell's rule (web_profile.rs on platform/linux): name Safari, and name Linux,
        // because an agent that claims a Mac has the player's attestation refused about forty
        // seconds in.
        "Mozilla/5.0 (X11; Linux {}) AppleWebKit/605.1.15 (KHTML, like Gecko) {}",
        std::env::consts::ARCH,
        bridge::SAFARI_USER_AGENT_SUFFIX
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_data_never_becomes_a_diagnostic_or_state() {
        let mut load = Load {
            listener: None,
            seek: OfficialSeek::default(),
            token: "private".into(),
            generation: 1,
            video_id: "abcdefghijk".into(),
            last_page_sequence: 0,
            heard_playing: false,
            play_requests: 0,
        };
        let url = "https://music.youtube.com/watch?secret=private";
        let mut body = serde_json::json!({
            "version": bridge::EVENT_VERSION, "token": "private", "generation": 1,
            "videoId": "private", "sequence": 1, "state": "playing", "currentTime": 0,
            "duration": 1, "isAdvertisement": true, "volume": 1, "muted": false
        });
        for field in ["videoId", "state"] {
            body[field] = "private".into();
            assert_eq!(
                accept(&mut load, url, &body.to_string()).unwrap_err(),
                "invalid sample"
            );
            body[field] = if field == "state" {
                "playing"
            } else {
                "abcdefghijk"
            }
            .into();
        }
        assert!(
            accept(&mut load, url, r#"{"probe":true,"data":"private"}"#).unwrap_err()
                == "an invalid bridge message"
        );
        assert!(
            accept(&mut load, url, &body.to_string())
                .unwrap()
                .is_advertisement
        );
    }
}

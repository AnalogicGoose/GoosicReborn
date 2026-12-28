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

mod drawing;
#[cfg(any(not(target_os = "macos"), test))]
mod former;
mod input;
mod login;
mod navigation;
#[cfg(target_os = "macos")]
mod now_playing;
mod personal;
mod play;
mod profile;
mod storage;
use goosic_web_host::protocol::Outcome;
use std::io::Write;
use std::time::{Duration, Instant};

use goosic_shell_support::page_swap::{self, EarlySwitchDecision};
use goosic_shell_support::{bridge, official_seek::OfficialSeek, playback};
use goosic_web_host::protocol::{Code, Command, Engine, Event as Report, Moved, Rejection, State};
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
    Personal(personal::Reply),
    Erased(uuid::Uuid, bool),
    PlayResult(uuid::Uuid, Outcome),
    SeekFailed(String),
    NavigationRefused(String),
    Load {
        video_id: String,
        generation: u64,
        start_position: f64,
        volume: Option<f64>,
        title: String,
    },
    /// What the page calls the video it left the song for, with the load's token.
    PageTitle(String, String, String),
    /// What an account's page said of its session as an advertisement began, with the load's token.
    Session(String, String),
    /// A page setting answered, with the load's token.
    Setting(String, Setting, String),
    /// A media key or a button of Now Playing, with the load's token.
    #[cfg(target_os = "macos")]
    Media(String, goosic_web_host::protocol::MediaCommand),
    /// Whether the page took what Now Playing is to show.
    #[cfg(target_os = "macos")]
    Presented(String, bool),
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
    /// The song itself has been heard, not only an advertisement before it.
    heard_song: bool,
    /// The listener wants silence, whatever the page starts by itself.
    paused: bool,
    gain: Option<f64>,
    title: String,
    /// How many other versions of the song have been loaded in its place.
    adoptions: u32,
    /// Reports in a row about some other video.
    stray: u32,
    moved_on: bool,
    settings: Settings,
    /// Whether to ask the page about its session at the first advertisement. Never for a guest,
    /// who has none.
    asks_session: bool,
    drawing: drawing::Drawing,
    /// What Now Playing shows, kept for a document that was not ready to be told.
    #[cfg(target_os = "macos")]
    shown: Option<goosic_web_host::protocol::Shown>,
    #[cfg(target_os = "macos")]
    presented: bool,
}

impl Load {
    /// Whether a song that sounds may be hidden. The page can still report the old level after the
    /// listener has turned the volume to 0, and must not be hidden again for it.
    fn may_hide(&self) -> bool {
        self.settings.settled() && self.gain.is_none_or(|gain| gain > 0.)
    }

    /// Whether this report is the first of an advertisement on an account's page.
    fn is_first_advertisement(&mut self, event: &bridge::BridgeEvent) -> bool {
        event.is_advertisement && std::mem::take(&mut self.asks_session)
    }

    /// Whether the document holds some other video by now, so that Play has to load the song again.
    fn play_needs_reload(&self, generation: u64) -> bool {
        self.moved_on && self.generation == generation
    }

    /// Count only fresh, validated reports which `accept` classified as another video.
    /// The second one ends this document's turn; later reports cannot end it twice.
    fn noted_elsewhere(&mut self) -> bool {
        if self.moved_on {
            return false;
        }
        self.stray += 1;
        if self.stray < page_swap::STRAY_REPORTS_TO_ACT {
            return false;
        }
        self.moved_on = true;
        true
    }

    /// Play was pressed, or the shell asks a silent page. A song heard before needs only that. One
    /// that was not may have no media element yet, so the host goes on asking once it has.
    fn asked_to_play(&mut self) {
        self.paused = false;
        self.play_requests = if self.heard_playing {
            bridge::PLAY_ATTEMPTS
        } else {
            0
        };
    }

    /// Whether to ask the page to play after this report, until it is heard playing. Never while an
    /// answer is awaited: a new request takes the place of the one before it in the page.
    fn asks_again(&mut self, state: &str) -> bool {
        let asks = !self.heard_playing
            && state == "paused"
            && self.listener.is_none()
            && self.play_requests < bridge::PLAY_ATTEMPTS;
        self.play_requests += u32::from(asks);
        asks
    }
}

#[cfg(target_os = "macos")]
fn present(view: &wry::WebView, load: &mut Load, proxy: &EventLoopProxy<UserEvent>) {
    load.presented = true;
    let (proxy, token) = (proxy.clone(), load.token.clone());
    now_playing::show(view, load.shown.as_ref(), move |took| {
        let _ = proxy.send_event(UserEvent::Presented(token.clone(), took));
    });
}

/// The two switches on the official page that change which song plays.
#[derive(Clone, Copy)]
enum Setting {
    Automix,
    SongVersion,
}

/// How many more times each is looked for: they are drawn some time after the player.
struct Settings {
    automix: u32,
    song_version: u32,
    next: Instant,
}

impl Settings {
    fn new(now: Instant) -> Self {
        Self {
            automix: bridge::AUTOMIX_ATTEMPTS,
            song_version: bridge::SONG_VERSION_ATTEMPTS,
            next: now,
        }
    }

    /// The scripts to run now. The page reports about twice a second, which is the clock.
    fn due(&mut self, now: Instant) -> Vec<(Setting, &'static str)> {
        if now < self.next {
            return Vec::new();
        }
        self.next = now + Duration::from_millis(450);
        let mut due = Vec::new();
        if self.automix > 0 {
            self.automix -= 1;
            due.push((Setting::Automix, bridge::AUTOMIX_OFF_SCRIPT));
        }
        if self.song_version > 0 {
            self.song_version -= 1;
            due.push((Setting::SongVersion, bridge::SONG_VERSION_SCRIPT));
        }
        due
    }

    /// Whether nothing is left to look for.
    fn settled(&self) -> bool {
        self.automix == 0 && self.song_version == 0
    }

    fn answered(&mut self, which: Setting, answer: &str) {
        match which {
            Setting::Automix if answer != "absent" => self.automix = 0,
            Setting::SongVersion if bridge::song_version_settled(answer) => self.song_version = 0,
            _ => {}
        }
    }
}

/// What the page's player calls the video it is showing; empty when it cannot be read.
const PAGE_TITLE_SCRIPT: &str = r#"(() => {
  const data = document.getElementById('movie_player')?.getVideoData?.();
  return data && data.video_id ? String(data.title || '') : '';
})()"#;

/// Two flags of the page's own configuration and nothing else.
const SESSION_SCRIPT: &str = r#"(() => {
  const flag = (name) => {
    const value = window.ytcfg?.get?.(name);
    return typeof value === 'boolean' ? value : null;
  };
  return JSON.stringify([flag('LOGGED_IN'), flag('IS_SUBSCRIBER')]);
})()"#;

/// Whether the page is signed in and has Premium, as far as it said.
fn session_flags(answer: &str) -> (Option<bool>, Option<bool>) {
    serde_json::from_str(answer).unwrap_or_default()
}

/// The lease-wide sample sequence. It survives a new load within the same generation.
struct Lease {
    generation: u64,
    sequence: u64,
}

fn main() {
    if let Some(base) = dirs::data_local_dir() {
        match storage::sweep(&base) {
            Ok(abandoned) => {
                #[cfg(target_os = "macos")]
                for id in abandoned {
                    profile::erase(id, |_| {});
                }
                #[cfg(not(target_os = "macos"))]
                drop(abandoned);
            }
            Err(_) => eprintln!("goosic-web-host: staged profile cleanup unavailable"),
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

    // The account's reader has a window of its own: on a Mac each view fills its window.
    let library = WindowBuilder::new()
        .with_title("Goosic library")
        .with_visible(false)
        .build(&event_loop)
        .expect("the library window");
    let mut reader = personal::Reader::default();

    let mut web_view: Option<wry::WebView> = None;
    let mut load: Option<Load> = None;
    let mut lease: Option<Lease> = None;

    let mut profile: Option<Profile> = None;
    let mut session: Option<login::Session> = None;
    #[cfg(target_os = "macos")]
    let mut signing_in = false;
    event_loop.run(move |event, target, control_flow| {
        *control_flow = wake(&load, &session, &reader);
        match event {
            Event::NewEvents(StartCause::Init) => report(&Report::Ready { engine: ENGINE }),
            Event::UserEvent(UserEvent::StdinClosed)
            | Event::UserEvent(UserEvent::Command(Command::Quit {})) => {
                session = None;
                web_view = None;
                reader = personal::Reader::default();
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
            Event::WindowEvent {
                window_id,
                event: tao::event::WindowEvent::CloseRequested,
                ..
            } if session.as_ref().is_some_and(|s| s.owns(window_id)) => {
                login::Session::finish(&mut session, None, false)
            }
            Event::UserEvent(UserEvent::Login(reply)) => {
                login::Session::receive(&mut session, reply)
            }
            Event::UserEvent(UserEvent::Personal(reply)) => {
                reader.receive(reply);
                reader.tick(profile.as_mut(), &library, &proxy);
            }
            Event::UserEvent(UserEvent::Erased(id, erased)) => {
                if erased {
                    report(&Report::Erased {
                        webkit_profile_id: id.to_string(),
                    });
                } else {
                    error(Code::Unavailable);
                }
            }
            Event::UserEvent(UserEvent::Command(Command::Erase { webkit_profile_id })) => {
                let id = uuid::Uuid::parse_str(&webkit_profile_id).ok().filter(|id| {
                    *id != bridge::GUEST_PROFILE_ID
                        && !profile.as_ref().is_some_and(|open| open.id == *id)
                });
                let Some(id) = id else {
                    error(Code::InvalidCommand);
                    return;
                };
                let sender = proxy.clone();
                profile::erase(id, move |erased| {
                    let _ = sender.send_event(UserEvent::Erased(id, erased));
                });
            }
            Event::MainEventsCleared => {
                login::Session::tick(&mut session, &proxy);
                reader.tick(profile.as_mut(), &library, &proxy);
                if let (Some(view), Some(current)) = (&web_view, &mut load) {
                    drawing::tell(view, current.drawing.tick(Instant::now()));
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
                match profile.as_mut() {
                    // Ready before the first page asks: loading it takes seconds.
                    Some(active) if id != bridge::GUEST_PROFILE_ID => {
                        reader.warm(active, &library, &proxy);
                    }
                    Some(_) => {}
                    None => error(Code::Unavailable),
                }
            }
            Event::UserEvent(UserEvent::Command(command)) if profile.is_none() => {
                let request_id = match command {
                    Command::Begin { request_id }
                    | Command::Commit { request_id }
                    | Command::Cancel { request_id }
                    | Command::Read { request_id, .. }
                    | Command::Change { request_id, .. }
                    | Command::Picture { request_id }
                    | Command::Membership { request_id } => Some(request_id),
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
                reader.close();
                login::Session::finish(&mut session, None, false);
                profile = None;
            }
            Event::UserEvent(UserEvent::Command(Command::Begin { request_id })) => {
                login::Session::begin(&mut session, request_id, target, &proxy)
            }
            Event::UserEvent(UserEvent::Command(Command::Commit { request_id })) => {
                login::Session::finish(&mut session, Some(request_id), true)
            }
            Event::UserEvent(UserEvent::Command(Command::Cancel { request_id })) => {
                login::Session::finish(&mut session, Some(request_id), false)
            }
            Event::UserEvent(UserEvent::Command(Command::Read {
                request_id,
                reader: source,
                cursor,
            })) => {
                reader.read(request_id, source, cursor);
                reader.tick(profile.as_mut(), &library, &proxy);
            }
            Event::UserEvent(UserEvent::Command(Command::Change { request_id, change })) => {
                reader.change(request_id, &change);
                reader.tick(profile.as_mut(), &library, &proxy);
            }
            Event::UserEvent(UserEvent::Command(Command::Picture { request_id })) => {
                reader.picture(request_id);
                reader.tick(profile.as_mut(), &library, &proxy);
            }
            Event::UserEvent(UserEvent::Command(Command::Membership { request_id })) => {
                reader.membership(request_id);
                reader.tick(profile.as_mut(), &library, &proxy);
            }
            Event::UserEvent(UserEvent::Load {
                video_id,
                generation,
                start_position,
                volume,
                title,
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
                let started = start(
                    active,
                    &window,
                    Song {
                        video_id,
                        generation,
                        start_position,
                        gain: volume,
                        title,
                        adoptions: 0,
                        paused: false,
                    },
                    &proxy,
                );
                match started {
                    Some((view, started)) => (web_view, load) = (Some(view), Some(started)),
                    None => error(Code::Unavailable),
                }
            }
            Event::UserEvent(UserEvent::Setting(token, which, answer)) => {
                if let Some(current) = load.as_mut().filter(|l| l.token == token) {
                    current.settings.answered(which, &answer);
                }
            }
            Event::UserEvent(UserEvent::Session(token, answer)) => {
                if let Some(current) = load.as_ref().filter(|l| l.token == token) {
                    let (signed_in, premium) = session_flags(&answer);
                    report(&Report::Advertised {
                        generation: current.generation,
                        signed_in,
                        premium,
                    });
                }
            }
            Event::UserEvent(UserEvent::PageTitle(token, page_video, page_title)) => {
                let Some(current) = load.as_ref().filter(|l| l.token == token) else {
                    return;
                };
                let decision = page_swap::decide_early_switch(
                    &page_swap::EarlySwitch {
                        requested_video_id: &current.video_id,
                        page_video_id: &page_video,
                        page_title: &page_title,
                        adoptions: current.adoptions,
                    },
                    Some(&current.video_id),
                    &current.title,
                );
                match (decision, profile.as_mut()) {
                    // The version is loaded afresh. This document's observer pauses anything but
                    // the video it was made for, so adopting it in place could never play.
                    (EarlySwitchDecision::Adopt { video_id }, Some(active)) => {
                        let song = Song {
                            video_id,
                            generation: current.generation,
                            start_position: current.seek.pending(),
                            gain: current.gain,
                            title: current.title.clone(),
                            adoptions: current.adoptions + 1,
                            paused: current.paused,
                        };
                        web_view = None;
                        load = None;
                        match start(active, &window, song, &proxy) {
                            Some((view, started)) => (web_view, load) = (Some(view), Some(started)),
                            None => error(Code::Unavailable),
                        }
                    }
                    _ => report(&Report::MovedOn {
                        generation: current.generation,
                        outcome: Moved::Refused,
                    }),
                }
            }
            #[cfg(target_os = "macos")]
            Event::UserEvent(UserEvent::Media(token, press)) => {
                if let Some(current) = load.as_ref().filter(|l| l.token == token) {
                    report(&Report::Media {
                        generation: current.generation,
                        press,
                    });
                }
            }
            #[cfg(target_os = "macos")]
            Event::UserEvent(UserEvent::Presented(token, took)) => {
                if let Some(current) = load.as_mut().filter(|l| l.token == token) {
                    current.presented &= took;
                }
            }
            #[cfg(target_os = "macos")]
            Event::UserEvent(UserEvent::Command(Command::Present { generation, shown })) => {
                // Nothing to show it in while the page is replaced; the next change says it again.
                let current = load.as_mut().filter(|l| l.generation == generation);
                if let (Some(view), Some(current)) = (&web_view, current) {
                    current.shown = shown;
                    present(view, current, &proxy);
                }
            }
            #[cfg(not(target_os = "macos"))]
            Event::UserEvent(UserEvent::Command(Command::Present { .. })) => {
                error(Code::Unavailable)
            }
            // The page has gone on to a song of its own choosing, which must not be what Play
            // starts. The one Rust granted is loaded again, from its beginning.
            Event::UserEvent(UserEvent::Command(Command::Play { generation }))
                if load
                    .as_ref()
                    .is_some_and(|l| l.play_needs_reload(generation)) =>
            {
                let (Some(active), Some(current)) = (profile.as_mut(), load.take()) else {
                    error(Code::NoProfile);
                    return;
                };
                web_view = None;
                let song = Song {
                    video_id: current.video_id,
                    generation,
                    start_position: 0.,
                    gain: current.gain,
                    title: current.title,
                    adoptions: current.adoptions,
                    paused: false,
                };
                match start(active, &window, song, &proxy) {
                    Some((view, started)) => (web_view, load) = (Some(view), Some(started)),
                    None => error(Code::Unavailable),
                }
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
                        current.asked_to_play();
                        let pending = play::Pending::new(Instant::now());
                        let script = pending.script();
                        current.listener = Some(pending);
                        script
                    }
                    Command::Pause { generation } if generation == current.generation => {
                        current.play_requests = bridge::PLAY_ATTEMPTS;
                        current.listener = None;
                        current.paused = true;
                        bridge::PAUSE_SCRIPT.into()
                    }
                    Command::Volume { generation, volume } if generation == current.generation => {
                        current.gain = Some(volume);
                        // Before the sound goes, not once the page has said so.
                        if volume <= 0. {
                            drawing::tell(view, current.drawing.show());
                        }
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
                let accepted = accept(current, &url, &body);
                if let Some(view) = &web_view {
                    let seen = match &accepted {
                        Ok(event) => {
                            let may_hide = current.may_hide();
                            current.drawing.report(event, may_hide, Instant::now())
                        }
                        Err(_) => current.drawing.show(),
                    };
                    drawing::tell(view, seen);
                }
                if let (Some(view), false) = (&web_view, current.moved_on) {
                    for (which, script) in current.settings.due(Instant::now()) {
                        ask(
                            view,
                            script,
                            &proxy,
                            &current.token,
                            move |token, answer| UserEvent::Setting(token, which, answer),
                        );
                    }
                }
                match accepted {
                    Ok(event) => {
                        #[cfg(target_os = "macos")]
                        if let (Some(view), false) = (&web_view, current.presented) {
                            present(view, current, &proxy);
                        }
                        if current.is_first_advertisement(&event) {
                            if let Some(view) = &web_view {
                                ask(
                                    view,
                                    SESSION_SCRIPT,
                                    &proxy,
                                    &current.token,
                                    UserEvent::Session,
                                );
                            }
                        }
                        // A pause sent while the page was still loading had nothing to pause.
                        if current.paused && event.state == "playing" {
                            if let Some(view) = &web_view {
                                let _ = view.evaluate_script(bridge::PAUSE_SCRIPT);
                            }
                        }
                        if let (Some(view), Some(script)) =
                            (&web_view, current.seek.observe(&event))
                        {
                            seek(view, &script, &current.token, proxy.clone());
                        }
                        // Ask the page to play until it is heard playing, as the Mac host does
                        // after a load. An advertisement plays too: it is reported, never skipped.
                        if current.asks_again(&event.state) {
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
                    Err(Refusal::Elsewhere(page_video)) => {
                        if !current.noted_elsewhere() {
                            return;
                        }
                        let Some(view) = &web_view else { return };
                        // Rust granted one song. The page's own choice must not keep sounding.
                        let _ = view.evaluate_script(bridge::PAUSE_SCRIPT);
                        if current.heard_song {
                            report(&Report::MovedOn {
                                generation: current.generation,
                                outcome: Moved::Ended,
                            });
                        } else {
                            ask(
                                view,
                                PAGE_TITLE_SCRIPT,
                                &proxy,
                                &current.token,
                                |token, title| UserEvent::PageTitle(token, page_video, title),
                            );
                        }
                    }
                    Err(Refusal::Invalid) => report(&Report::Rejected {
                        reason: Rejection::InvalidSample,
                    }),
                }
            }
            _ => {}
        }
        if !matches!(*control_flow, ControlFlow::ExitWithCode(_)) {
            *control_flow = wake(&load, &session, &reader);
        }
        #[cfg(target_os = "macos")]
        {
            // Only a sign-in is something to type into, and only then is this an app one can see.
            use tao::platform::macos::{ActivationPolicy, EventLoopWindowTargetExtMacOS};
            let open = session.as_ref().is_some_and(login::Session::is_open);
            if std::mem::replace(&mut signing_in, open) != open {
                target.set_activation_policy_at_runtime(if open {
                    ActivationPolicy::Regular
                } else {
                    ActivationPolicy::Prohibited
                });
                if open {
                    target.show_application();
                    session.as_ref().inspect(|session| session.focus());
                }
            }
        }
    });
}

fn wake(
    load: &Option<Load>,
    session: &Option<login::Session>,
    reader: &personal::Reader,
) -> ControlFlow {
    let play = load
        .as_ref()
        .and_then(|l| l.listener.as_ref())
        .map(|p| p.deadline);
    let drawing = load.as_ref().and_then(|l| l.drawing.wake());
    play.into_iter()
        .chain(drawing)
        .chain(session.as_ref().map(login::Session::wake))
        .chain(reader.wake())
        .min()
        .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
}

enum Refusal {
    /// Nothing of why is kept: a reason can quote the page.
    Invalid,
    /// The page is showing this video instead. Never reported: the shell learns only that the
    /// page moved on.
    Elsewhere(String),
}

/// The same two checks the native hosts make, in the same order: where the message came from,
/// then the shared validation against this load.
fn accept(load: &mut Load, url: &str, body: &str) -> Result<bridge::BridgeEvent, Refusal> {
    if !goosic_shell_support::login::is_exact_completion_origin(url) {
        return Err(Refusal::Invalid);
    }
    let event = bridge::parse_event(body.as_bytes()).ok_or(Refusal::Invalid)?;
    let elsewhere = event.video_id != load.video_id;
    // An advertisement belongs to the granted recording in the protocol. A malformed
    // different-video advertisement is not evidence that the page moved on.
    if elsewhere && (event.is_advertisement || !bridge::is_valid_video_id(&event.video_id)) {
        return Err(Refusal::Invalid);
    }
    // Validate a potential new recording against its own identifier, but require the
    // same document, lease and strictly increasing page sequence as an ordinary sample.
    // Rejection details can contain page-supplied identifiers; do not retain them.
    let expected_video = if elsewhere {
        &event.video_id
    } else {
        &load.video_id
    };
    if bridge::rejection_reason(
        &event,
        Some(&load.token),
        Some(load.generation),
        Some(expected_video),
        load.last_page_sequence,
    )
    .is_some()
        || !matches!(event.state.as_str(), "paused" | "playing" | "ended")
    {
        return Err(Refusal::Invalid);
    }
    load.last_page_sequence = event.sequence;
    if elsewhere {
        return Err(Refusal::Elsewhere(event.video_id));
    }
    load.stray = 0;
    load.heard_song |=
        page_swap::heard_playing(&event.state, event.duration, event.is_advertisement);
    load.heard_playing |= playback::has_started(
        &event.state,
        event.current_time,
        event.buffering.unwrap_or(false),
        event.is_advertisement,
    );
    Ok(event)
}

/// Runs a script whose answer is a string, and sends it back marked with the load it was for.
fn ask(
    view: &wry::WebView,
    script: &str,
    proxy: &EventLoopProxy<UserEvent>,
    token: &str,
    event: impl FnOnce(String, String) -> UserEvent + Send + 'static,
) {
    let (proxy, token) = (proxy.clone(), token.to_owned());
    // The callback is an `Fn`, though a script answers once.
    let event = std::sync::Mutex::new(Some(event));
    let _ = view.evaluate_script_with_callback(script, move |raw| {
        let answer = serde_json::from_str::<String>(&raw).unwrap_or_default();
        if let Some(event) = event.lock().ok().and_then(|mut event| event.take()) {
            let _ = proxy.send_event(event(token.clone(), answer));
        }
    });
}

/// One song to load, and what the listener has asked of it so far.
struct Song {
    video_id: String,
    generation: u64,
    start_position: f64,
    gain: Option<f64>,
    title: String,
    adoptions: u32,
    paused: bool,
}

fn start(
    profile: &mut Profile,
    window: &tao::window::Window,
    song: Song,
    proxy: &EventLoopProxy<UserEvent>,
) -> Option<(wry::WebView, Load)> {
    let token = uuid::Uuid::new_v4().to_string();
    let observer = bridge::observer_script_for(
        &token,
        song.generation,
        &song.video_id,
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
    let observer = match song.gain {
        Some(gain) => format!("{}\n{observer}", bridge::volume_bootstrap(gain, false)),
        None => observer,
    };
    let view = build_web_view(
        profile,
        window,
        &song.video_id,
        &observer,
        token.clone(),
        proxy.clone(),
    )
    .ok()?;
    let load = Load {
        listener: None,
        seek: OfficialSeek::new(song.start_position),
        token,
        generation: song.generation,
        video_id: song.video_id,
        last_page_sequence: 0,
        heard_playing: false,
        play_requests: if song.paused {
            bridge::PLAY_ATTEMPTS
        } else {
            0
        },
        heard_song: false,
        paused: song.paused,
        gain: song.gain,
        title: song.title,
        adoptions: song.adoptions,
        stray: 0,
        moved_on: false,
        settings: Settings::new(Instant::now()),
        asks_session: profile.id != bridge::GUEST_PROFILE_ID,
        drawing: drawing::Drawing::new(cfg!(windows)),
        #[cfg(target_os = "macos")]
        shown: None,
        #[cfg(target_os = "macos")]
        presented: true,
    };
    Some((view, load))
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
    #[cfg(target_os = "macos")]
    let media = (proxy.clone(), token.clone());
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

    let builder = with_user_agent(builder);

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        // Wayland has no window handle to parent to; GTK's own container works on both.
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("tao's GTK container");
        let view = builder.build_gtk(vbox)?;
        profile.settle(&view);
        navigation::protect(&view, bridge::allows_player_document, refused);
        view.load_url(&url)?;
        Ok(view)
    }
    #[cfg(target_os = "macos")]
    {
        // Built empty: the scripts have to be there before the document is.
        let view = builder.build(window)?;
        let (proxy, token) = media;
        now_playing::install(&view, move |press| {
            let _ = proxy.send_event(UserEvent::Media(token.clone(), press));
        });
        view.load_url(&url)?;
        Ok(view)
    }
    #[cfg(windows)]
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
                    title,
                }) => UserEvent::Load {
                    video_id,
                    generation,
                    start_position,
                    volume: Some(volume),
                    title: title.unwrap_or_default(),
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
                            title: String::new(),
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

/// The browser each surface says it is. WebView2's own agent is a browser's already.
fn with_user_agent(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    // WKWebView's own agent names no browser, and YouTube Music then serves a page with no player.
    // The Mac host appends the Safari suffix; `wry` can only replace the whole agent, so this is
    // WKWebView's default with that suffix.
    #[cfg(target_os = "macos")]
    let builder = builder.with_user_agent(format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 \
         (KHTML, like Gecko) {}",
        bridge::SAFARI_USER_AGENT_SUFFIX
    ));
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let builder = builder.with_user_agent(linux_user_agent());
    builder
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

    const URL: &str = "https://music.youtube.com/watch?secret=private";

    fn loaded() -> Load {
        Load {
            listener: None,
            seek: OfficialSeek::default(),
            token: "private".into(),
            generation: 1,
            video_id: "abcdefghijk".into(),
            last_page_sequence: 0,
            heard_playing: false,
            play_requests: 0,
            heard_song: false,
            paused: false,
            gain: None,
            title: "A song".into(),
            adoptions: 0,
            stray: 0,
            moved_on: false,
            settings: Settings::new(Instant::now()),
            asks_session: true,
            drawing: drawing::Drawing::new(cfg!(windows)),
            #[cfg(target_os = "macos")]
            shown: None,
            #[cfg(target_os = "macos")]
            presented: true,
        }
    }

    fn sample(video_id: &str, sequence: u64, advertisement: bool) -> String {
        serde_json::json!({
            "version": bridge::EVENT_VERSION, "token": "private", "generation": 1,
            "videoId": video_id, "sequence": sequence, "state": "playing", "currentTime": 0,
            "duration": 1, "isAdvertisement": advertisement, "volume": 1, "muted": false
        })
        .to_string()
    }

    #[test]
    fn an_accounts_page_is_asked_about_its_session_once_an_advertisement_begins() {
        let url = "https://music.youtube.com/";
        let mut load = loaded();
        let mut heard = |sequence, advertisement| {
            let body = sample("abcdefghijk", sequence, advertisement);
            let event = accept(&mut load, url, &body).ok().unwrap();
            load.is_first_advertisement(&event)
        };
        assert!(!heard(1, false));
        assert!(heard(2, true));
        assert!(!heard(3, true));
    }

    #[test]
    fn a_session_is_only_what_the_page_said_of_it() {
        assert_eq!(session_flags("[true,false]"), (Some(true), Some(false)));
        assert_eq!(session_flags("[false,null]"), (Some(false), None));
        assert_eq!(session_flags(""), (None, None));
        assert_eq!(session_flags(r#"["name",1]"#), (None, None));
    }

    #[test]
    fn play_loads_the_song_again_only_once_the_page_has_left_it() {
        let mut load = loaded();
        let generation = load.generation;
        assert!(!load.play_needs_reload(generation));
        load.moved_on = true;
        assert!(load.play_needs_reload(generation));
        assert!(!load.play_needs_reload(generation + 1), "a stale command");
    }

    #[test]
    fn only_another_video_in_the_same_document_means_the_page_moved_on() {
        let mut load = loaded();
        assert!(accept(&mut load, URL, &sample("abcdefghijk", 1, true)).is_ok());
        assert!(!load.heard_song, "an advertisement is not the song");
        assert!(accept(&mut load, URL, &sample("abcdefghijk", 2, false)).is_ok());
        assert!(load.heard_song);
        assert!(matches!(
            accept(&mut load, URL, &sample("zyxwvutsrqp", 3, false)),
            Err(Refusal::Elsewhere(video)) if video == "zyxwvutsrqp"
        ));
        // A document this load replaced says nothing about the song playing now.
        load.token = "newer".into();
        assert!(matches!(
            accept(&mut load, URL, &sample("zyxwvutsrqp", 4, false)),
            Err(Refusal::Invalid)
        ));
    }

    #[test]
    fn stale_or_duplicate_wrong_video_reports_cannot_end_the_current_recording() {
        let mut load = loaded();
        let observe = |load: &mut Load, body: &str| match accept(load, URL, body) {
            Err(Refusal::Elsewhere(_)) => load.noted_elsewhere(),
            _ => false,
        };
        assert!(!observe(&mut load, &sample("abcdefghijk", 10, false)));
        assert!(load.heard_song);
        assert!(!observe(&mut load, &sample("zyxwvutsrqp", 9, false)));
        assert!(!observe(&mut load, &sample("zyxwvutsrqp", 10, false)));
        assert_eq!(load.stray, 0);
        assert_eq!(load.last_page_sequence, 10);

        let one = sample("zyxwvutsrqp", 11, false);
        assert!(!observe(&mut load, &one));
        assert_eq!((load.stray, load.last_page_sequence), (1, 11));
        for _ in 0..3 {
            assert!(
                !observe(&mut load, &one),
                "a replay is not another observation"
            );
        }
        assert_eq!((load.stray, load.last_page_sequence), (1, 11));
        // A delayed report from the correct recording cannot reset the streak either.
        assert!(!observe(&mut load, &sample("abcdefghijk", 10, false)));
        assert_eq!(load.stray, 1);
        assert!(!observe(&mut load, &sample("abcdefghijk", 12, false)));
        assert_eq!(
            load.stray, 0,
            "a fresh report of the current recording ends the streak"
        );
        // Two genuinely new reports still have exactly the old behavior.
        assert!(!observe(&mut load, &sample("zyxwvutsrqp", 13, false)));
        assert!(observe(&mut load, &sample("zyxwvutsrqp", 14, false)));
        assert!(load.moved_on);
        assert!(!observe(&mut load, &sample("zyxwvutsrqp", 15, false)));
    }

    #[test]
    fn invalid_wrong_video_samples_and_ads_never_enter_the_stray_counter() {
        let mut load = loaded();
        let good = sample("zyxwvutsrqp", 2, false);
        for (field, value) in [
            ("token", serde_json::json!("older")),
            ("generation", serde_json::json!(2)),
            ("version", serde_json::json!(999)),
            ("videoId", serde_json::json!("invalid")),
            ("duration", serde_json::json!(-5)),
            ("volume", serde_json::json!(2)),
            ("state", serde_json::json!("unknown")),
            ("isAdvertisement", serde_json::json!(true)),
        ] {
            let mut bad: serde_json::Value = serde_json::from_str(&good).unwrap();
            bad[field] = value;
            assert!(
                matches!(
                    accept(&mut load, URL, &bad.to_string()),
                    Err(Refusal::Invalid)
                ),
                "invalid {field}"
            );
            assert_eq!(load.last_page_sequence, 0);
            assert!(!load.heard_song);
            assert_eq!(load.stray, 0);
        }
        assert!(matches!(
            accept(&mut load, "https://example.invalid", &good),
            Err(Refusal::Invalid)
        ));
        // The actual advertisement sample of the granted recording remains accepted,
        // without marking the song heard; the subsequent fresh audio remains normal.
        assert!(accept(&mut load, URL, &sample("abcdefghijk", 1, true)).is_ok());
        assert!(!load.heard_song);
        assert!(accept(&mut load, URL, &sample("abcdefghijk", 2, false)).is_ok());
        assert!(load.heard_song);
    }

    /// `play()` makes an element say it is playing before it has any data, and the page may still
    /// swap its source. Asking it to play must not end there.
    #[test]
    fn a_page_that_has_no_data_yet_is_not_heard_playing() {
        let mut load = loaded();
        let mut body: serde_json::Value =
            serde_json::from_str(&sample("abcdefghijk", 1, false)).unwrap();
        body["buffering"] = true.into();
        assert!(accept(&mut load, URL, &body.to_string()).is_ok());
        assert!(!load.heard_playing, "nothing has played");
        body["sequence"] = 2.into();
        body["buffering"] = false.into();
        body["currentTime"] = 1.into();
        assert!(accept(&mut load, URL, &body.to_string()).is_ok());
        assert!(load.heard_playing);
    }

    #[test]
    fn an_advertisement_is_heard_playing() {
        let mut load = loaded();
        assert!(accept(&mut load, URL, &sample("abcdefghijk", 1, true)).is_ok());
        assert!(load.heard_playing);
    }

    /// The shell asks after four seconds, and the media element may only come later.
    #[test]
    fn a_play_leaves_the_host_asking_until_the_song_is_heard() {
        let mut load = loaded();
        load.play_requests = bridge::PLAY_ATTEMPTS;
        load.asked_to_play();
        load.listener = Some(play::Pending::new(Instant::now()));
        assert!(!load.asks_again("paused"), "the answer is still to come");
        load.listener = None;
        assert!(!load.asks_again("playing"));
        for _ in 0..bridge::PLAY_ATTEMPTS {
            assert!(load.asks_again("paused"));
        }
        assert!(!load.asks_again("paused"), "it does not ask for ever");
    }

    #[test]
    fn a_play_in_a_song_already_heard_is_asked_once() {
        let mut load = loaded();
        load.heard_playing = true;
        load.asked_to_play();
        assert!(!load.asks_again("paused"));
    }

    #[test]
    fn the_page_settings_are_asked_for_until_they_answer() {
        let now = Instant::now();
        let mut settings = Settings::new(now);
        assert_eq!(settings.due(now).len(), 2);
        assert!(!settings.settled());
        assert!(settings.due(now).is_empty(), "not again at once");
        settings.answered(Setting::Automix, "absent");
        settings.answered(Setting::SongVersion, "pending");
        assert_eq!(settings.due(now + Duration::from_secs(1)).len(), 2);
        settings.answered(Setting::Automix, "turned off");
        settings.answered(Setting::SongVersion, "song");
        assert!(settings.due(now + Duration::from_secs(2)).is_empty());
        assert!(settings.settled());
    }

    #[test]
    fn a_report_from_before_the_volume_went_to_0_does_not_hide_the_page_again() {
        let mut load = loaded();
        load.drawing = drawing::Drawing::new(true);
        (load.settings.automix, load.settings.song_version) = (0, 0);
        load.gain = Some(0.5);
        let body =
            sample("abcdefghijk", 1, false).replace("\"currentTime\":0", "\"currentTime\":9");
        let event = accept(&mut load, URL, &body).ok().expect("the song");
        let report = |load: &mut Load| {
            let may_hide = load.may_hide();
            load.drawing.report(&event, may_hide, Instant::now())
        };
        assert_eq!(report(&mut load), Some(false));
        load.gain = Some(0.);
        assert_eq!(load.drawing.show(), Some(true));
        assert_eq!(report(&mut load), None, "still the old level");
        load.gain = Some(0.5);
        assert_eq!(report(&mut load), Some(false));
    }

    #[test]
    fn page_data_never_becomes_a_diagnostic_or_state() {
        let mut load = loaded();
        let url = URL;
        let mut body = serde_json::json!({
            "version": bridge::EVENT_VERSION, "token": "private", "generation": 1,
            "videoId": "private", "sequence": 1, "state": "playing", "currentTime": 0,
            "duration": 1, "isAdvertisement": true, "volume": 1, "muted": false
        });
        for field in ["videoId", "state"] {
            body[field] = "private".into();
            assert!(matches!(
                accept(&mut load, url, &body.to_string()),
                Err(Refusal::Invalid)
            ));
            body[field] = if field == "state" {
                "playing"
            } else {
                "abcdefghijk"
            }
            .into();
        }
        assert!(matches!(
            accept(&mut load, url, r#"{"probe":true,"data":"private"}"#),
            Err(Refusal::Invalid)
        ));
        assert!(accept(&mut load, url, &body.to_string()).is_ok_and(|event| event.is_advertisement));
    }
}

//! The one WebKitGTK renderer that plays the official YouTube Music page.
//!
//! The shell never produces online audio itself. It asks Rust for the `officialWebView` lease, and
//! only then does this host load the official player page, with an observer that reports what the
//! page's media element is really doing. What counts as a trustworthy report is decided by
//! `goosic-shell-support`'s bridge rules, the same ones every shell applies. What is here is only
//! WebKitGTK: making the view, installing the scripts, receiving the messages, running commands.
//!
//! Two properties are load-bearing. The bridge lives in a script world of its own: the page shares
//! the DOM with the observer but not its JavaScript scope, so it cannot see the handler to post to
//! it. That is how Linux gets the origin guarantee macOS gets from a security origin. And a network
//! session belongs to a profile and can only be given to a view as it is built, so a different
//! account means a new renderer inside a container that stays put.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use goosic_shell_support::bridge::{self, BridgeEvent};
use goosic_shell_support::page_swap;
use goosic_shell_support::playback::clamp_volume;
use gtk::prelude::*;
use gtk::{gio, glib};
use uuid::Uuid;
use webkit6::prelude::*;
use webkit6::{LoadEvent, UserContentInjectedFrames, UserScript, UserScriptInjectionTime};

use crate::playback::{OfficialGrant, RendererLoss};
use crate::web_profile;

/// The bridge's script world. The page cannot reach anything registered in it.
const SCRIPT_WORLD: &str = "goosic";

/// How long a quiesce waits for the page before giving up on it. A hung web process must not hold
/// Rust's lease forever; forgetting the load's identity still stops its late reports.
const QUIESCE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a player page may take to finish loading before its web process counts as hung.
/// YouTube Music's page finishes in a second or two; this leaves room for a slow network while
/// still never leaving a listener in front of a player that will not answer.
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);

/// Installed in the page world before YouTube Music starts. Its media elements can default to
/// full volume or be reset by the page; correcting a later bridge report is already too late to
/// prevent a loud burst. The setter and play guards cap output synchronously, while the observer
/// still reports the real media state to Rust.
///
/// Two things keep the guard from fighting. First, a clamp needs a real overshoot, more than
/// `TOLERANCE`. WebKitGTK plays through GStreamer and PulseAudio, and Pulse keeps a stream's
/// volume as an integer, so 0.323 comes back as 0.3230000138 and WebKit fires `volumechange`
/// with it. Clamping that hair re-sets 0.323, which comes back high again: the guard used to loop
/// with the audio sink about 400 times a second from the first second of every song, which
/// flooded the page until it stopped reading the stream (segments arrived as zero bytes and
/// playback died once the buffer ran out) and, through the observer's report on every event,
/// froze the window. Second, as the Windows shell does, YouTube's own saved volume is primed to
/// the chosen one before the player starts and its player is told every change, so it never
/// tries to put its own louder level back.
const VOLUME_GUARD_SCRIPT: &str = r#"function(initialToken, initialVolume, initialMuted) {
  // Above any rounding the audio sink adds on the way back, far below anything audible.
  const TOLERANCE = 0.001;
  const prime = (level, mute) => {
    try {
      const now = Date.now();
      const data = JSON.stringify({ volume: Math.round(level * 100), muted: Boolean(mute) });
      localStorage.setItem('yt-player-volume',
        JSON.stringify({ data, expiration: now + 2592000000, creation: now }));
      sessionStorage.setItem('yt-player-volume', JSON.stringify({ data, creation: now }));
    } catch (_) { /* Storage can be unavailable; the guards below still hold the level. */ }
  };
  prime(initialVolume, initialMuted);
  const find = name => {
    for (let owner = HTMLMediaElement.prototype; owner; owner = Object.getPrototypeOf(owner)) {
      const descriptor = Object.getOwnPropertyDescriptor(owner, name);
      if (descriptor) return { owner, descriptor };
    }
    return null;
  };
  const volume = find('volume');
  const muted = find('muted');
  if (!volume?.descriptor?.get || !volume.descriptor.set ||
      !muted?.descriptor?.get || !muted.descriptor.set) return;
  let chosenVolume = initialVolume;
  let chosenMuted = initialMuted;
  const apply = media => {
    if (volume.descriptor.get.call(media) > chosenVolume + TOLERANCE)
      volume.descriptor.set.call(media, chosenVolume);
    if (chosenMuted && !muted.descriptor.get.call(media))
      muted.descriptor.set.call(media, true);
  };
  let volumeIntercepted = false;
  let muteIntercepted = false;
  try {
    if (volume.descriptor.configurable) {
      Object.defineProperty(volume.owner, 'volume', {
        configurable: true, enumerable: volume.descriptor.enumerable,
        get() { return volume.descriptor.get.call(this); },
        set(value) { volume.descriptor.set.call(this, Math.min(value, chosenVolume)); }
      });
      volumeIntercepted = true;
    }
    if (muted.descriptor.configurable) {
      Object.defineProperty(muted.owner, 'muted', {
        configurable: true, enumerable: muted.descriptor.enumerable,
        get() { return muted.descriptor.get.call(this); },
        set(value) { muted.descriptor.set.call(this, chosenMuted || value); }
      });
      muteIntercepted = true;
    }
  } catch (_) { /* The play and element guards below still cap new media. */ }
  const originalPlay = HTMLMediaElement.prototype.play;
  const guardedPlay = function(...args) {
    apply(this);
    return originalPlay.apply(this, args);
  };
  try { HTMLMediaElement.prototype.play = guardedPlay; } catch (_) {}
  const playIntercepted = HTMLMediaElement.prototype.play === guardedPlay;
  const seen = new WeakSet();
  const scan = () => {
    for (const media of document.querySelectorAll('audio,video')) {
      apply(media);
      if (seen.has(media)) continue;
      seen.add(media);
      media.addEventListener('volumechange', () => apply(media), { passive: true });
    }
  };
  new MutationObserver(scan).observe(document, { childList: true, subtree: true });
  document.addEventListener('DOMContentLoaded', scan, { once: true });
  Object.defineProperty(window, '__goosicVolumeGuard', {
    value: Object.freeze({
      token: initialToken,
      synchronous: volumeIntercepted && muteIntercepted && playIntercepted,
      set(nextVolume, nextMuted) {
        if (!Number.isFinite(nextVolume) || nextVolume < 0 || nextVolume > 1) return 'invalid';
        chosenVolume = nextVolume;
        chosenMuted = Boolean(nextMuted);
        prime(chosenVolume, chosenMuted);
        // Only what differs is written: a write that changes nothing still makes the sink
        // report back, and every report is an event the page and the observer handle.
        for (const media of document.querySelectorAll('audio,video')) {
          if (Math.abs(volume.descriptor.get.call(media) - chosenVolume) > TOLERANCE)
            volume.descriptor.set.call(media, chosenVolume);
          if (muted.descriptor.get.call(media) !== chosenMuted)
            muted.descriptor.set.call(media, chosenMuted);
        }
        // The player's own idea of the volume follows, as on Windows, so it never sets back a
        // level of its own.
        const player = document.getElementById('movie_player');
        if (player && typeof player.setVolume === 'function') {
          try {
            player.setVolume(Math.round(chosenVolume * 100));
            if (chosenMuted) player.mute(); else player.unMute();
          } catch (_) { /* The element guards above already hold the level. */ }
        }
        return this.synchronous ? 'guarded' : 'fallback';
      }
    }), configurable: false, writable: false
  });
  scan();
}"#;

/// One script a load installs: what runs, in which world, and whether it runs before the page's
/// own scripts. Kept apart from WebKit so the order and placement the volume guard depends on can
/// be tested without a display.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadScript {
    pub source: String,
    /// `None` is the page's own world; anything else is an isolated world the page cannot reach.
    pub world: Option<&'static str>,
    /// Whether it runs at document start, before any of the page's scripts.
    pub at_start: bool,
}

/// The scripts a load installs, in the order they are added.
///
/// The media-session and volume guards run in the page's own world at document start: an isolated
/// world has its own wrappers of the page's objects, so a guard there would leave the page's media
/// untouched, and a guard that arrives after the page has started its media is already too late to
/// stop a burst. The observer runs in the bridge's world, where the page cannot see its handler.
pub fn load_scripts(
    token: &str,
    generation: u64,
    video_id: &str,
    volume: f64,
    muted: bool,
) -> Vec<LoadScript> {
    let volume = clamp_volume(volume).unwrap_or(1.0);
    vec![
        LoadScript {
            source: bridge::MEDIA_SESSION_GUARD_SCRIPT.to_owned(),
            world: None,
            at_start: true,
        },
        LoadScript {
            source: format!(
                "({VOLUME_GUARD_SCRIPT})({}, {volume:.3}, {muted});",
                bridge::js_string_literal(token),
            ),
            world: None,
            at_start: true,
        },
        LoadScript {
            source: bridge::observer_script(token, generation, video_id),
            world: Some(SCRIPT_WORLD),
            at_start: false,
        },
    ]
}

/// Whether the page's answer to a volume-guard update lets the view be heard. Only a guard that
/// confirmed it caps volume synchronously does; a fallback, a refusal, an error or silence keeps
/// the whole view muted, because a capped report after the fact cannot take back a loud burst.
pub fn guard_unmutes(result: &Result<Option<String>, String>) -> bool {
    matches!(result, Ok(Some(json)) if json == "\"guarded\"")
}

/// Owned description of an early video switch reported by the official page before playback started.
pub struct PageSwapReport {
    pub requested_video_id: String,
    pub page_video_id: String,
    pub page_title: String,
    /// How many versions this choice has already been replaced with.
    pub adoptions: u32,
}

/// Where the host tells the shell what happened.
pub struct Handlers {
    pub on_event: Box<dyn Fn(BridgeEvent)>,
    pub on_status: Box<dyn Fn(String)>,
    /// The official app followed its own "up next" away from the video Goosic asked for. Goosic
    /// owns the queue, so the shell decides what plays instead.
    pub on_page_advanced: Box<dyn Fn(String)>,
    /// The official app switched to another video before the requested track was heard playing.
    pub on_page_swapped: Box<dyn Fn(PageSwapReport)>,
    /// What the loaded page contains, for when playback does not start and the page is the reason.
    pub on_diagnostics: Box<dyn Fn(String)>,
    /// The renderer crashed, or the player page failed to load under a load Goosic made. The load's
    /// identity is already forgotten and the view muted when this is called.
    pub on_renderer_lost: Box<dyn Fn(RendererLoss)>,
}

/// The identity of the current load, which every report must match.
struct Expectation {
    /// Not a credential: it keeps an old document's messages from being believed after a reload.
    token: String,
    generation: u64,
    video_id: String,
}

enum Verdict {
    Accepted,
    Rejected {
        reason: String,
        superseded: bool,
    },
    MovedOn(String),
    SwappedEarly {
        requested: String,
        actual: String,
        token: String,
    },
    Ignore,
}

pub struct OfficialHost {
    container: gtk::Box,
    view: RefCell<Option<webkit6::WebView>>,
    profile: Cell<Uuid>,
    expected: RefCell<Option<Expectation>>,
    last_sequence: Cell<u64>,
    advertisement: Cell<bool>,
    heard_requested: Cell<bool>,
    stray_reports: Cell<u32>,
    page_swap_handled: Cell<bool>,
    adoptions: Cell<u32>,
    desired_volume: Cell<f64>,
    desired_muted: Cell<bool>,
    volume_guard_sequence: Cell<u64>,
    warned_volume_guard: Cell<bool>,
    /// Counts loads, so a watchdog or a delayed start can tell whether its load is still current.
    load_serial: Cell<u64>,
    /// The load whose page last finished loading.
    finished_serial: Cell<u64>,
    /// A player page with media is loaded, so the next load has something to pause first.
    document_live: Cell<bool>,
    handlers: Handlers,
}

impl OfficialHost {
    pub fn new(handlers: Handlers) -> Rc<OfficialHost> {
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        // The renderer has to be in the widget tree to be realised and to play. Nobody looks at it,
        // so it is one pixel and ignores the pointer.
        // A size request is only a minimum, and a web view asks to expand, so the container also
        // refuses to grow and clips what it holds.
        container.set_size_request(1, 1);
        container.set_hexpand(false);
        container.set_vexpand(false);
        container.set_halign(gtk::Align::Start);
        container.set_valign(gtk::Align::Start);
        container.set_overflow(gtk::Overflow::Hidden);
        container.set_can_target(false);
        container.set_focusable(false);
        let host = Rc::new(OfficialHost {
            container,
            view: RefCell::new(None),
            profile: Cell::new(bridge::GUEST_PROFILE_ID),
            expected: RefCell::new(None),
            last_sequence: Cell::new(0),
            advertisement: Cell::new(false),
            heard_requested: Cell::new(false),
            stray_reports: Cell::new(0),
            page_swap_handled: Cell::new(false),
            adoptions: Cell::new(0),
            desired_volume: Cell::new(1.0),
            desired_muted: Cell::new(false),
            volume_guard_sequence: Cell::new(0),
            warned_volume_guard: Cell::new(false),
            load_serial: Cell::new(0),
            finished_serial: Cell::new(0),
            document_live: Cell::new(false),
            handlers,
        });
        host.rebuild_renderer();
        host
    }

    /// The mount point, which stays in the window while renderers come and go inside it.
    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    /// The video of the current load, if one is loaded.
    pub fn loaded_video_id(&self) -> Option<String> {
        self.expected
            .borrow()
            .as_ref()
            .map(|expected| expected.video_id.clone())
    }

    pub fn is_loaded_for(&self, generation: u64) -> bool {
        self.view.borrow().is_some()
            && self
                .expected
                .borrow()
                .as_ref()
                .is_some_and(|expected| expected.generation == generation)
    }

    pub fn is_advertisement(&self) -> bool {
        self.advertisement.get()
    }

    /// Moves playback onto a profile's own cookies and storage. The shell releases Rust's lease
    /// first, which is what makes tearing the old renderer down safe.
    pub fn bind_profile(self: &Rc<Self>, profile: Uuid) {
        if self.profile.get() == profile {
            return;
        }
        self.profile.set(profile);
        self.rebuild_renderer();
    }

    fn rebuild_renderer(self: &Rc<Self>) {
        // The old document is going away, so nothing it might still say is worth accepting.
        self.invalidate_expectations();
        self.document_live.set(false);
        let old = self.view.borrow_mut().take();
        if let Some(old) = old {
            old.stop_loading();
            if let Some(content) = old.user_content_manager() {
                content.remove_all_scripts();
            }
            self.container.remove(&old);
        }
        let view = build_view(self.profile.get());
        view.set_size_request(1, 1);
        view.set_hexpand(false);
        view.set_vexpand(false);
        self.attach(&view);
        self.container.append(&view);
        *self.view.borrow_mut() = Some(view);
    }

    fn attach(self: &Rc<Self>, view: &webkit6::WebView) {
        // The main frame stays on the player; advertisements load in subframes and are left alone.
        web_profile::guard_navigation(view, is_official_page);

        let weak = Rc::downgrade(self);
        view.connect_load_changed(move |view, event| {
            if event == LoadEvent::Started {
                view.set_is_muted(true);
                return;
            }
            if event != LoadEvent::Finished {
                return;
            }
            let Some(host) = weak.upgrade() else {
                return;
            };
            // The blank document a detach loads finishes loading too; calling that ready would be
            // a lie.
            if host.expected.borrow().is_none() {
                return;
            }
            host.finished_serial.set(host.load_serial.get());
            host.document_live.set(true);
            host.status("Official host is ready; waiting for a validated player event.");
            host.sync_volume_guard();
            host.probe_page();
            let token = host.expected.borrow().as_ref().map(|e| e.token.clone());
            if let Some(token) = token {
                host.turn_off_automix(token.clone(), 0);
                host.prefer_song_version(token, 0);
            }
        });

        let weak = Rc::downgrade(self);
        view.connect_web_process_terminated(move |view, reason| {
            let loss = match reason {
                // Goosic ends a process only by rebuilding the renderer, which already forgot the
                // load, so nothing anyone was waiting for is lost.
                webkit6::WebProcessTerminationReason::TerminatedByApi => return,
                webkit6::WebProcessTerminationReason::ExceededMemoryLimit => {
                    RendererLoss::OutOfMemory
                }
                _ => RendererLoss::Crashed,
            };
            if let Some(host) = weak.upgrade() {
                host.lose_renderer(view, loss, &format!("{reason:?}"));
            }
        });

        let weak = Rc::downgrade(self);
        view.connect_load_failed(move |view, _, uri, error| {
            // A load Goosic replaced, or one the navigation guard stopped, is not a failure.
            let replaced = error.matches(webkit6::NetworkError::Cancelled)
                || error.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange);
            if replaced || !uri.contains("/watch") {
                return false;
            }
            if let Some(host) = weak.upgrade() {
                host.lose_renderer(view, RendererLoss::LoadFailed, error.message());
            }
            false
        });

        if let Some(content) = view.user_content_manager() {
            if content.register_script_message_handler(bridge::HANDLER_NAME, Some(SCRIPT_WORLD)) {
                let weak = Rc::downgrade(self);
                content.connect_script_message_received(
                    Some(bridge::HANDLER_NAME),
                    move |_, value| {
                        if let (Some(host), Some(json)) = (weak.upgrade(), value.to_json(0)) {
                            host.handle_message(json.as_bytes());
                        }
                    },
                );
            }
        }
    }

    /// Loads the official page for `video_id` under `grant`, which only
    /// [`crate::playback::Player::official_grant`] can make and only while Rust holds the
    /// `officialWebView` lease. The page starts playing as soon as it can, so there is no way to
    /// call this without one.
    pub fn load(
        self: &Rc<Self>,
        video_id: &str,
        grant: OfficialGrant,
        volume: f64,
        muted: bool,
        adoptions: u32,
    ) {
        let generation = grant.generation();
        let view = self.view.borrow().clone();
        let Some(view) = view else {
            self.status("Official host is not attached to the window.");
            return;
        };
        if !bridge::is_valid_video_id(video_id) {
            self.status("That is not a YouTube Music video id.");
            return;
        }
        let token = Uuid::new_v4().to_string();
        *self.expected.borrow_mut() = Some(Expectation {
            token: token.clone(),
            generation,
            video_id: video_id.to_owned(),
        });
        self.last_sequence.set(0);
        self.advertisement.set(false);
        self.heard_requested.set(false);
        self.stray_reports.set(0);
        self.page_swap_handled.set(false);
        self.adoptions.set(adoptions);
        self.desired_volume.set(clamp_volume(volume).unwrap_or(1.0));
        self.desired_muted.set(muted);
        self.volume_guard_sequence.set(0);
        self.warned_volume_guard.set(false);
        // Keep the whole view silent until its new document confirms the page-world guard.
        view.set_is_muted(true);

        // Each load gets its own observer carrying this load's identity, so a document from an
        // earlier load can never satisfy the checks a report has to pass.
        let allow = format!("https://{}/*", bridge::ALLOWED_HOST);
        if let Some(content) = view.user_content_manager() {
            content.remove_all_scripts();
            for script in load_scripts(
                &token,
                generation,
                video_id,
                self.desired_volume.get(),
                self.desired_muted.get(),
            ) {
                let time = if script.at_start {
                    UserScriptInjectionTime::Start
                } else {
                    UserScriptInjectionTime::End
                };
                let script = match script.world {
                    None => UserScript::new(
                        &script.source,
                        UserContentInjectedFrames::TopFrame,
                        time,
                        &[allow.as_str()],
                        &[],
                    ),
                    Some(world) => UserScript::for_world(
                        &script.source,
                        UserContentInjectedFrames::TopFrame,
                        time,
                        world,
                        &[allow.as_str()],
                        &[],
                    ),
                };
                content.add_script(&script);
            }
        }
        // The id was validated above, so it cannot change the shape of the URL.
        let uri = format!("https://{}/watch?v={video_id}", bridge::ALLOWED_HOST);
        let serial = self.load_serial.get().wrapping_add(1);
        self.load_serial.set(serial);
        let weak = Rc::downgrade(self);
        let start = move || {
            let Some(host) = weak.upgrade() else {
                return;
            };
            // A newer load replaced this one while the old page was pausing.
            if host.load_serial.get() != serial {
                return;
            }
            view.load_uri(&uri);
            host.watch_load(serial);
        };
        // Leaving a page whose media is playing tears its GStreamer pipeline down mid-stream, and
        // WebKitGTK's media source pipeline can deadlock there: the main thread waits for the
        // streaming thread, which waits for the main thread. The web process then answers
        // nothing again and every later load queues behind it. Pausing first lets the pipeline
        // stop cleanly; the pause is bounded, so a page that will not answer cannot hold the load.
        if self.document_live.replace(false) {
            self.quiesce(start);
        } else {
            start();
        }
        self.status(&format!("Official host loading {video_id}…"));
    }

    /// Ends the web process of a load whose page never finished. The shell is told the renderer
    /// was lost, as for a crash, and reloads the track once in a new process.
    fn watch_load(self: &Rc<Self>, serial: u64) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(LOAD_TIMEOUT, move || {
            let Some(host) = weak.upgrade() else {
                return;
            };
            if host.load_serial.get() != serial || host.finished_serial.get() == serial {
                return;
            }
            let view = host.view.borrow().clone();
            if let Some(view) = view {
                host.lose_renderer(
                    &view,
                    RendererLoss::Hung,
                    "the player page never finished loading",
                );
                // Reported as ended by request, which the termination handler ignores: the loss
                // was already reported above.
                view.terminate_web_process();
            }
        });
    }

    /// Starts the loaded page's media. Like `load` it needs a grant, and the grant must be for the
    /// generation the page was loaded under: a play for an older lease is refused, not sent.
    pub fn play(self: &Rc<Self>, grant: OfficialGrant) {
        let loaded = self
            .expected
            .borrow()
            .as_ref()
            .map(|expected| expected.generation);
        if !admits(loaded, &grant) {
            self.status("The official player was not loaded under the current lease.");
            return;
        }
        self.run_on_media("media => { media.play(); return 'play-requested'; }");
    }

    pub fn pause(self: &Rc<Self>) {
        self.run_on_media("media => { media.pause(); return 'pause-requested'; }");
    }

    /// Asks for a position. Like play and pause this is a request: the position has not moved until
    /// the player reports it back.
    pub fn seek(self: &Rc<Self>, seconds: f64) {
        if !seconds.is_finite() || seconds < 0.0 {
            return;
        }
        if self.advertisement.get() {
            self.status("Seeking is unavailable while the official player shows an advertisement.");
            return;
        }
        let script = format!(
            "(() => {{
  const candidates = [
    document.querySelector('#movie_player'),
    document.querySelector('ytmusic-player'),
    document.querySelector('ytmusic-player-bar')
  ];
  const player = candidates.find(c => c && typeof c.seekTo === 'function');
  if (!player) return 'seek-unsupported';
  player.seekTo({seconds:.3}, true);
  return 'seek-requested';
}})();"
        );
        let weak = Rc::downgrade(self);
        // The page defines seekTo; the isolated observer world cannot see that API.
        self.evaluate_in_world(&script, None, move |result| {
            let Some(host) = weak.upgrade() else {
                return;
            };
            match result {
                Err(failure) => host.status(&format!("The player refused the seek: {failure}.")),
                Ok(Some(json)) if json.contains("seek-unsupported") => {
                    host.status("This official player page does not expose its seek API.")
                }
                Ok(_) => {}
            }
        });
    }

    pub fn set_volume(self: &Rc<Self>, volume: f64) {
        if self.advertisement.get() {
            self.status("Volume is unchanged while the official player shows an advertisement.");
            return;
        }
        let Some(volume) = clamp_volume(volume) else {
            return;
        };
        self.desired_volume.set(volume);
        self.sync_volume_guard();
    }

    pub fn set_muted(self: &Rc<Self>, muted: bool) {
        if self.advertisement.get() {
            self.status("Mute is unavailable while the official player shows an advertisement.");
            return;
        }
        self.desired_muted.set(muted);
        self.sync_volume_guard();
    }

    /// Updates the page-world guard and its current media elements together. A fallback is kept
    /// for a WebKit build that refuses to install the synchronous property interceptors.
    fn sync_volume_guard(self: &Rc<Self>) {
        let Some(token) = self
            .expected
            .borrow()
            .as_ref()
            .map(|expected| expected.token.clone())
        else {
            return;
        };
        let sequence = self.volume_guard_sequence.get().wrapping_add(1);
        self.volume_guard_sequence.set(sequence);
        let script = format!(
            "(() => {{
  const guard = window.__goosicVolumeGuard;
  if (guard?.token === {}) return guard.set({:.3}, {});
  for (const media of document.querySelectorAll('audio,video')) {{
    media.volume = {:.3};
    media.muted = {};
  }}
  return 'fallback';
}})();",
            bridge::js_string_literal(&token),
            self.desired_volume.get(),
            self.desired_muted.get(),
            self.desired_volume.get(),
            self.desired_muted.get()
        );
        let weak = Rc::downgrade(self);
        self.evaluate_in_world(&script, None, move |result| {
            let Some(host) = weak.upgrade() else {
                return;
            };
            if host
                .expected
                .borrow()
                .as_ref()
                .map(|expected| expected.token.as_str())
                != Some(token.as_str())
                || host.volume_guard_sequence.get() != sequence
            {
                return;
            }
            let view = host.view.borrow().clone();
            if guard_unmutes(&result) {
                if let Some(view) = view {
                    view.set_is_muted(false);
                }
                return;
            }
            let failure = match result {
                Err(_) => "the page could not update its volume guard",
                _ => "the page rejected its volume guard",
            };
            let loading = view.as_ref().is_some_and(|view| view.is_loading());
            if let Some(view) = view {
                view.set_is_muted(true);
            }
            if !loading && !host.warned_volume_guard.replace(true) {
                diag!("goosic: {failure}; WebKit playback is muted for safety");
                host.status("Volume protection is unavailable; WebKit playback is muted.");
            }
        });
    }

    /// Pauses every media element on the page, then calls `done` — or calls it after
    /// `QUIESCE_TIMEOUT` if the page never answers.
    pub fn quiesce(self: &Rc<Self>, done: impl FnOnce() + 'static) {
        let slot: OnceSlot = Rc::new(RefCell::new(Some(Box::new(done))));
        let from_page = slot.clone();
        self.evaluate(
            "Array.from(document.querySelectorAll('audio,video')).forEach(media => media.pause()); 'quiesced';",
            move |_| fire(&from_page),
        );
        glib::timeout_add_local_once(QUIESCE_TIMEOUT, move || fire(&slot));
    }

    /// Forgets the current load's identity. Call after media is quiesced and before Rust's lease is
    /// released, so a late report from the old document cannot be forwarded.
    pub fn invalidate_expectations(&self) {
        *self.expected.borrow_mut() = None;
        // A start waiting on the old page's pause, or a load watchdog, belongs to the load being
        // forgotten; moving the serial on makes both stand down.
        self.load_serial.set(self.load_serial.get().wrapping_add(1));
        self.last_sequence.set(0);
        self.advertisement.set(false);
        self.heard_requested.set(false);
        self.stray_reports.set(0);
        self.page_swap_handled.set(false);
    }

    /// Quiesces and returns the renderer to a document that can play nothing.
    pub fn detach(self: &Rc<Self>, done: impl FnOnce() + 'static) {
        self.invalidate_expectations();
        let weak = Rc::downgrade(self);
        self.quiesce(move || {
            if let Some(host) = weak.upgrade() {
                host.blank();
            }
            done();
        });
    }

    fn blank(&self) {
        self.document_live.set(false);
        let view = self.view.borrow().clone();
        if let Some(view) = view {
            view.stop_loading();
            if let Some(content) = view.user_content_manager() {
                content.remove_all_scripts();
            }
            view.load_html("<!doctype html><title>Goosic</title>", None);
        }
    }

    /// Reports what the loaded page contains. When no report ever arrives the cause is almost
    /// always the page — a consent wall, a redirect, a player that never made a media element — and
    /// that is invisible in a renderer one pixel wide.
    pub fn probe_page(self: &Rc<Self>) {
        let script = "(() => {
  const media = document.querySelectorAll('audio,video');
  return JSON.stringify({
    title: document.title || '',
    media: media.length,
    readyState: media[0] ? media[0].readyState : -1,
    paused: media[0] ? media[0].paused : null
  });
})();";
        let weak = Rc::downgrade(self);
        self.evaluate(script, move |result| {
            let Some(host) = weak.upgrade() else {
                return;
            };
            let report = match result {
                Ok(Some(json)) => json,
                Ok(None) => "The page probe returned nothing.".to_owned(),
                Err(failure) => format!("The page probe failed: {failure}."),
            };
            (host.handlers.on_diagnostics)(report);
        });
    }

    fn run_on_media(self: &Rc<Self>, function: &str) {
        let script = format!(
            "(() => {{ const media = document.querySelector('audio,video'); if (!media) return 'no-media'; return ({function})(media); }})();"
        );
        let weak = Rc::downgrade(self);
        self.evaluate(&script, move |result| {
            if let (Err(failure), Some(host)) = (result, weak.upgrade()) {
                host.status(&format!(
                    "The official player refused the command: {failure}."
                ));
            }
        });
    }

    /// Whether `token` still names the load that is expected, so a retry for a replaced page stops.
    fn expects_token(&self, token: &str) -> bool {
        self.expected
            .borrow()
            .as_ref()
            .is_some_and(|expected| expected.token == token)
    }

    /// Turns the page's Automix off for this load, as macOS and Windows do, so a song plays to its
    /// end and Goosic's queue (and its autoplay) decides what follows. With Automix on, YouTube
    /// Music fades into a track of its own choosing before the requested one ends, and the queue
    /// never hears a real end. The switch renders after the player, so it is looked for for a
    /// while. It runs in the page's own world: the switch's `checked` property is the page's.
    fn turn_off_automix(self: &Rc<Self>, token: String, attempt: u32) {
        if attempt >= bridge::AUTOMIX_ATTEMPTS || !self.expects_token(&token) {
            return;
        }
        let weak = Rc::downgrade(self);
        self.evaluate_in_world(bridge::AUTOMIX_OFF_SCRIPT, None, move |result| {
            let Some(host) = weak.upgrade() else {
                return;
            };
            let answer = script_answer(result);
            if answer != "absent" {
                diag!("goosic: automix {answer}");
                return;
            }
            glib::timeout_add_local_once(Duration::from_millis(500), move || {
                host.turn_off_automix(token, attempt + 1);
            });
        });
    }

    /// Sets the page's Song/Video switch to Song for this load, as macOS and Windows do, so a
    /// song plays as the song and the page does not swap it for its music video. It stops once
    /// the requested track has been heard: switching then would read as the page moving on.
    fn prefer_song_version(self: &Rc<Self>, token: String, attempt: u32) {
        if attempt >= bridge::SONG_VERSION_ATTEMPTS || !self.expects_token(&token) {
            return;
        }
        if self.heard_requested.get() {
            diag!("goosic: song version: already playing");
            return;
        }
        let weak = Rc::downgrade(self);
        self.evaluate_in_world(bridge::SONG_VERSION_SCRIPT, None, move |result| {
            let Some(host) = weak.upgrade() else {
                return;
            };
            let answer = script_answer(result);
            if bridge::song_version_settled(&answer) {
                diag!("goosic: song version {answer}");
                return;
            }
            glib::timeout_add_local_once(Duration::from_millis(500), move || {
                host.prefer_song_version(token, attempt + 1);
            });
        });
    }

    /// Runs `script` in the bridge's world, which shares the page's DOM but not its scope, so the
    /// player can be driven without the page observing the driver. The result arrives as JSON.
    fn evaluate(&self, script: &str, done: impl FnOnce(Result<Option<String>, String>) + 'static) {
        self.evaluate_in_world(script, Some(SCRIPT_WORLD), done);
    }

    fn evaluate_in_world(
        &self,
        script: &str,
        world: Option<&str>,
        done: impl FnOnce(Result<Option<String>, String>) + 'static,
    ) {
        let view = self.view.borrow().clone();
        let Some(view) = view else {
            done(Err("the renderer is not attached".to_owned()));
            return;
        };
        view.evaluate_javascript(
            script,
            world,
            None,
            None::<&gio::Cancellable>,
            move |result| {
                done(
                    result
                        .map(|value| value.to_json(0).map(|json| json.to_string()))
                        .map_err(|error| error.message().to_owned()),
                )
            },
        );
    }

    fn handle_message(self: &Rc<Self>, body: &[u8]) {
        let Some(event) = bridge::parse_event(body) else {
            self.status("Rejected an invalid official-player bridge message.");
            return;
        };
        let verdict = {
            let expected = self.expected.borrow();
            let token = expected.as_ref().map(|e| e.token.as_str());
            let generation = expected.as_ref().map(|e| e.generation);
            let video = expected.as_ref().map(|e| e.video_id.as_str());
            // A report from the page a newer load replaced arrives after almost every track change.
            let superseded = Some(event.token.as_str()) != token;
            let stray = event.version == bridge::EVENT_VERSION
                && Some(event.token.as_str()) == token
                && Some(event.generation) == generation
                && !event.is_advertisement
                && bridge::is_valid_video_id(&event.video_id)
                && video.is_some_and(|video| video != event.video_id);
            if stray {
                if self.page_swap_handled.get() {
                    Verdict::Ignore
                } else {
                    let count = self.stray_reports.get() + 1;
                    self.stray_reports.set(count);
                    if count < page_swap::STRAY_REPORTS_TO_ACT {
                        Verdict::Ignore
                    } else {
                        self.page_swap_handled.set(true);
                        let requested = video.unwrap_or_default().to_owned();
                        if self.heard_requested.get() {
                            Verdict::MovedOn(requested)
                        } else {
                            Verdict::SwappedEarly {
                                requested,
                                actual: event.video_id.clone(),
                                token: token.unwrap_or_default().to_owned(),
                            }
                        }
                    }
                }
            } else {
                match bridge::rejection_reason(
                    &event,
                    token,
                    generation,
                    video,
                    self.last_sequence.get(),
                ) {
                    Some(reason) => Verdict::Rejected { reason, superseded },
                    None => Verdict::Accepted,
                }
            }
        };
        match verdict {
            Verdict::Ignore => {}
            Verdict::MovedOn(requested) => {
                self.status(
                    "The official app moved to its own next video; Goosic's queue decides.",
                );
                (self.handlers.on_page_advanced)(requested);
            }
            Verdict::SwappedEarly {
                requested,
                actual,
                token,
            } => {
                self.resolve_early_switch(requested, actual, token, 0);
            }
            // Late reports from a replaced page are the normal tail of a track change; they are
            // refused all the same, and logged rather than shown to the listener.
            Verdict::Rejected {
                reason,
                superseded: true,
            } => diag!("goosic: refused an official-player report: {reason}"),
            Verdict::Rejected { reason, .. } => {
                self.status(&format!("Rejected an official-player report: {reason}."))
            }
            Verdict::Accepted => {
                self.last_sequence.set(event.sequence);
                self.stray_reports.set(0);
                if page_swap::heard_playing(&event.state, event.duration, event.is_advertisement) {
                    self.heard_requested.set(true);
                }
                self.advertisement.set(event.is_advertisement);
                (self.handlers.on_event)(event);
            }
        }
    }

    /// Reads the player's own title for a video the page swapped to before the requested song
    /// was heard playing, retrying briefly while YouTube Music populates `getVideoData`.
    fn resolve_early_switch(
        self: &Rc<Self>,
        requested: String,
        actual: String,
        token: String,
        attempt: u8,
    ) {
        const MAX_ATTEMPTS: u8 = 8;
        let matches = self
            .expected
            .borrow()
            .as_ref()
            .is_some_and(|e| e.token == token);
        if !matches {
            return;
        }
        let script = format!(
            "(() => {{
  const player = document.querySelector('#movie_player');
  const data = player && typeof player.getVideoData === 'function' ? player.getVideoData() : null;
  if (data && data.video_id === {} && typeof data.title === 'string' && data.title.trim()) {{
    return data.title.trim();
  }}
  const bar = document.querySelector('ytmusic-player-bar .title');
  if (bar && bar.textContent && bar.textContent.trim()) return bar.textContent.trim();
  return '';
}})();",
            bridge::js_string_literal(&actual)
        );
        let weak = Rc::downgrade(self);
        let adoptions = self.adoptions.get();
        self.evaluate_in_world(&script, None, move |result| {
            let Some(host) = weak.upgrade() else {
                return;
            };
            let still_current = host
                .expected
                .borrow()
                .as_ref()
                .is_some_and(|e| e.token == token);
            if !still_current {
                return;
            }
            let title = result
                .ok()
                .flatten()
                .and_then(|json| serde_json::from_str::<String>(&json).ok())
                .unwrap_or_default();
            if title.is_empty() && attempt + 1 < MAX_ATTEMPTS {
                let weak = Rc::downgrade(&host);
                glib::timeout_add_local_once(Duration::from_millis(500), move || {
                    if let Some(host) = weak.upgrade() {
                        host.resolve_early_switch(requested, actual, token, attempt + 1);
                    }
                });
                return;
            }
            (host.handlers.on_page_swapped)(PageSwapReport {
                requested_video_id: requested,
                page_video_id: actual,
                page_title: title,
                adoptions,
            });
        });
    }

    /// Silences the view and forgets the load, then tells the shell. Acts only while a load is
    /// expected: once it is forgotten, a second signal for the same failure finds nothing to lose.
    fn lose_renderer(&self, view: &webkit6::WebView, loss: RendererLoss, detail: &str) {
        if self.expected.borrow().is_none() {
            return;
        }
        view.set_is_muted(true);
        self.invalidate_expectations();
        self.document_live.set(false);
        diag!("goosic: the official renderer was lost ({loss:?}): {detail}");
        (self.handlers.on_renderer_lost)(loss);
    }

    fn status(&self, message: &str) {
        (self.handlers.on_status)(message.to_owned());
    }
}

/// A callback shared by two paths that race to call it, of which only the first one does.
type OnceSlot = Rc<RefCell<Option<Box<dyn FnOnce()>>>>;

fn fire(slot: &OnceSlot) {
    let done = slot.borrow_mut().take();
    if let Some(done) = done {
        done();
    }
}

/// Builds a renderer whose cookies and storage belong to `profile`.
fn build_view(profile: Uuid) -> webkit6::WebView {
    let view = web_profile::profile_view(profile);
    view.set_hexpand(true);
    view.set_vexpand(true);
    view
}

/// Whether the player may navigate its main frame to `uri`.
///
/// The host must match exactly. The Swift shell compared a string prefix, which also admits
/// `music.youtube.com.evil.example`; a parsed host cannot be fooled that way. `about:blank` is
/// where a fresh view starts and carries no origin to be redirected to.
/// Whether a command carrying `grant` may reach the page loaded under `loaded`. Nothing loaded, or
/// a page loaded under another generation, admits nothing.
pub fn admits(loaded: Option<u64>, grant: &OfficialGrant) -> bool {
    loaded == Some(grant.generation())
}

pub(crate) fn is_official_page(uri: &str) -> bool {
    uri == "about:blank"
        || url::Url::parse(uri).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some(bridge::ALLOWED_HOST)
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
        })
}

/// The string a page script answered, or `absent` when it failed or answered something else.
fn script_answer(result: Result<Option<String>, String>) -> String {
    result
        .ok()
        .flatten()
        .and_then(|json| serde_json::from_str::<String>(&json).ok())
        .unwrap_or_else(|| "absent".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::Player;
    use goosic_protocol::{Owner, PlaybackState};

    #[test]
    fn a_page_script_answer_is_read_from_its_json_and_a_failure_counts_as_absent() {
        assert_eq!(
            script_answer(Ok(Some("\"turned off\"".to_owned()))),
            "turned off"
        );
        assert_eq!(script_answer(Ok(Some("null".to_owned()))), "absent");
        assert_eq!(script_answer(Ok(None)), "absent");
        assert_eq!(script_answer(Err("detached".to_owned())), "absent");
    }

    fn leased(generation: u64) -> Player {
        let mut player = Player::new();
        player.apply_lease(PlaybackState {
            account_id: None,
            owner: Owner::OfficialWebView,
            generation,
            sample_sequence: 0,
        });
        player
    }

    #[test]
    fn the_volume_guard_runs_in_the_page_world_before_the_page_and_before_the_observer() {
        let scripts = load_scripts("tok", 9, "dQw4w9WgXcQ", 0.25, false);
        assert_eq!(scripts.len(), 3);
        let guard = scripts
            .iter()
            .position(|script| script.source.contains("__goosicVolumeGuard"))
            .expect("a load installs the volume guard");
        let observer = scripts
            .iter()
            .position(|script| script.world == Some(SCRIPT_WORLD))
            .expect("a load installs the observer");
        assert!(guard < observer);
        assert_eq!(
            scripts[guard].world, None,
            "an isolated world cannot guard the page's media"
        );
        assert!(
            scripts[guard].at_start,
            "a guard after the page starts is too late"
        );
        assert!(scripts[0].at_start && scripts[0].world.is_none());
        assert!(scripts[guard].source.ends_with("(\"tok\", 0.250, false);"));
    }

    #[test]
    fn the_guard_starts_from_a_sane_volume_and_cannot_be_broken_out_of() {
        let loud = load_scripts("tok", 1, "dQw4w9WgXcQ", f64::NAN, true);
        assert!(loud[1].source.ends_with("(\"tok\", 1.000, true);"));
        let capped = load_scripts("tok", 1, "dQw4w9WgXcQ", 7.0, false);
        assert!(
            capped[1].source.ends_with("(\"tok\", 1.000, false);"),
            "{}",
            capped[1].source
        );
        let hostile = load_scripts("\"); alert(1); (\"", 1, "dQw4w9WgXcQ", 0.5, false);
        assert!(hostile[1]
            .source
            .contains(r#"("\"); alert(1); (\"", 0.500"#));
    }

    #[test]
    fn the_guard_caps_every_path_a_page_can_raise_volume_by() {
        // Setting volume is clamped to the chosen level, never passed through.
        assert!(VOLUME_GUARD_SCRIPT
            .contains("volume.descriptor.set.call(this, Math.min(value, chosenVolume))"));
        // Muting cannot be undone by the page while the listener has muted.
        assert!(
            VOLUME_GUARD_SCRIPT.contains("muted.descriptor.set.call(this, chosenMuted || value)")
        );
        // Play applies the cap before the original play runs.
        let play = VOLUME_GUARD_SCRIPT
            .find("const guardedPlay")
            .expect("play is guarded");
        let body = &VOLUME_GUARD_SCRIPT[play..];
        assert!(body.find("apply(this)").unwrap() < body.find("originalPlay.apply").unwrap());
        // New elements and the page's own volume changes are caught.
        assert!(VOLUME_GUARD_SCRIPT.contains("new MutationObserver(scan)"));
        assert!(VOLUME_GUARD_SCRIPT.contains("addEventListener('volumechange'"));
        // Only all three interceptors together count as synchronous.
        assert!(VOLUME_GUARD_SCRIPT
            .contains("synchronous: volumeIntercepted && muteIntercepted && playIntercepted"));
        // The page cannot replace the guard it is checked through.
        assert!(VOLUME_GUARD_SCRIPT.contains("configurable: false, writable: false"));
    }

    #[test]
    fn only_a_synchronous_guard_lets_the_view_be_heard() {
        assert!(guard_unmutes(&Ok(Some("\"guarded\"".into()))));
        for kept_muted in [
            Ok(Some("\"fallback\"".into())),
            Ok(Some("\"invalid\"".into())),
            Ok(Some("guarded".into())),
            Ok(None),
            Err("web process gone".into()),
        ] {
            assert!(!guard_unmutes(&kept_muted), "{kept_muted:?}");
        }
    }

    #[test]
    fn a_command_reaches_only_the_page_loaded_under_its_generation() {
        let grant = leased(3).official_grant().unwrap();
        assert!(admits(Some(3), &grant));
        assert!(!admits(None, &grant), "nothing is loaded");
        assert!(
            !admits(Some(2), &grant),
            "the page belongs to an older lease"
        );
        assert!(
            !admits(Some(4), &grant),
            "a grant cannot run ahead of the page either"
        );
    }

    #[test]
    fn only_the_official_host_itself_is_a_player_page() {
        assert!(is_official_page(
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ"
        ));
        assert!(is_official_page("about:blank"));
        // Each of these passes a prefix check and must not pass this one.
        assert!(!is_official_page(
            "https://music.youtube.com.evil.example/watch"
        ));
        assert!(!is_official_page("https://music.youtube.community/"));
        assert!(!is_official_page("https://user@music.youtube.com/"));
        assert!(!is_official_page("http://music.youtube.com/"));
        assert!(!is_official_page("https://music.youtube.com:8443/"));
        assert!(!is_official_page(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        ));
    }

    /// PulseAudio keeps a stream's volume as an integer, so after 0.323 is set the sink reports
    /// back a value a few millionths away and WebKit fires `volumechange` with it. The guard
    /// clamped that hair about 400 times a second, which starved the page until playback died
    /// and froze the window. This pins the tolerance that ends the loop.
    #[test]
    fn the_guard_ignores_the_audio_sinks_rounding_and_writes_only_what_differs() {
        let tolerance = VOLUME_GUARD_SCRIPT
            .split("const TOLERANCE = ")
            .nth(1)
            .and_then(|rest| rest.split(';').next())
            .and_then(|value| value.trim().parse::<f64>().ok())
            .expect("the guard declares its tolerance");
        // Pulse's integer volume, mapped back from its cubic scale, misses a linear 0.323 by at
        // most three of its 65536 steps scaled by the curve's slope there: about 2e-5.
        let pulse_error = 3.0 * 0.323_f64.powf(2.0 / 3.0) / 65536.0;
        assert!(
            tolerance > pulse_error * 10.0,
            "{tolerance} must swallow the sink's rounding"
        );
        assert!(tolerance <= 0.005, "{tolerance} must stay inaudible");
        // A clamp after an event needs a real overshoot; no bare comparison is left.
        assert!(VOLUME_GUARD_SCRIPT.contains("> chosenVolume + TOLERANCE)"));
        assert!(!VOLUME_GUARD_SCRIPT.contains("> chosenVolume)"));
        // An explicit new level writes only what differs, so an unchanged one causes no event.
        assert!(VOLUME_GUARD_SCRIPT
            .contains("Math.abs(volume.descriptor.get.call(media) - chosenVolume) > TOLERANCE"));
        assert!(VOLUME_GUARD_SCRIPT.contains("muted.descriptor.get.call(media) !== chosenMuted"));
    }

    #[test]
    fn youtubes_own_volume_follows_the_chosen_one_as_on_windows() {
        // Primed before the player starts, so its first choice is already the chosen level.
        assert!(VOLUME_GUARD_SCRIPT.contains("localStorage.setItem('yt-player-volume',"));
        assert!(VOLUME_GUARD_SCRIPT.contains("prime(initialVolume, initialMuted);"));
        let set = VOLUME_GUARD_SCRIPT
            .find("set(nextVolume, nextMuted)")
            .expect("the guard can be told a new level");
        let body = &VOLUME_GUARD_SCRIPT[set..];
        assert!(body.contains("prime(chosenVolume, chosenMuted);"));
        assert!(body.contains("player.setVolume(Math.round(chosenVolume * 100))"));
        assert!(body.contains("if (chosenMuted) player.mute(); else player.unMute();"));
    }
}

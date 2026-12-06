//! The half of the official playback bridge that is not tied to a WebKit.
//!
//! macOS drives a `WKWebView`, Linux a WebKitGTK `WebKitWebView`, and Windows will drive WebView2,
//! but what counts as a trustworthy event must not depend on which one is running. The wire shape,
//! the page observer, and the rules that reject an event live here so every host decides
//! identically; a second copy of [`rejection_reason`] would be a second answer to "may this play".
//!
//! The scripts are data the rules travel with, not code a shell runs on its own terms. They are
//! the versions on `development`; the macOS branch has since taught the observer to follow the
//! media element that is actually playing, and this copy is updated when that branch lands.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The only origin this bridge speaks to.
pub const ALLOWED_HOST: &str = "music.youtube.com";

/// The script message handler's name, on every platform.
pub const HANDLER_NAME: &str = "goosicBridge";

/// A bridge message larger than this is refused before it is parsed.
pub const MAX_BODY_BYTES: usize = 16 * 1024;

/// YouTube Music refuses to run its player under a bare engine user agent and shows "not optimized
/// for your browser" instead. Naming a Safari version makes the agent a complete Safari string,
/// which is what these engines actually are.
pub const SAFARI_USER_AGENT_SUFFIX: &str = "Version/18.5 Safari/605.1.15";

/// The stable identity of guest web storage. Account profiles supply their own; cookies are never
/// exported from any of them.
pub const GUEST_PROFILE_ID: Uuid = Uuid::from_u128(0x8E4CA2CD_373A_46E3_A5B0_9A2A7B3B5084);

/// The event version this build understands.
pub const EVENT_VERSION: i64 = 2;

/// The wire shape a page observer posts across the bridge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeEvent {
    pub version: i64,
    pub token: String,
    pub generation: u64,
    /// The observer writes `videoId`; the mapping is part of the contract.
    pub video_id: String,
    pub sequence: u64,
    pub state: String,
    pub current_time: f64,
    pub duration: f64,
    pub is_advertisement: bool,
    pub volume: f64,
    pub muted: bool,
    /// The media is neither paused nor ended but cannot advance: it is seeking or short of data.
    /// `None` when absent (an older observer) or `null`, matching the Swift copy's `Bool?`;
    /// read it as "not buffering". `state` keeps its meaning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffering: Option<bool>,
    /// `Date.now()` in the page at the moment `currentTime` was read, in epoch milliseconds.
    /// Message delivery takes time, so a shell that wants the position "now" needs to know when
    /// it was true. Absent from an older observer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampled_at: Option<f64>,
}

/// Decodes a message body, refusing an oversized one before it is parsed.
pub fn parse_event(body: &[u8]) -> Option<BridgeEvent> {
    if body.len() > MAX_BODY_BYTES {
        return None;
    }
    serde_json::from_slice(body).ok()
}

/// Why an event is not trustworthy, or `None` when it is.
///
/// Each check answers a different way a report can be wrong: an observer from an older build, a
/// document the host has already replaced, a lease that has moved on, a page that navigated to a
/// track nobody asked for, a replayed or reordered message, and numbers no media element can
/// produce.
pub fn rejection_reason(
    event: &BridgeEvent,
    expected_token: Option<&str>,
    expected_generation: Option<u64>,
    expected_video_id: Option<&str>,
    last_sequence: u64,
) -> Option<String> {
    if event.version != EVENT_VERSION {
        return Some(format!("unsupported bridge version {}", event.version));
    }
    if Some(event.token.as_str()) != expected_token {
        return Some("it came from a superseded document".to_owned());
    }
    if Some(event.generation) != expected_generation {
        return Some(format!(
            "generation {} is not the active lease",
            event.generation
        ));
    }
    if Some(event.video_id.as_str()) != expected_video_id {
        let described = if event.video_id.is_empty() {
            "no video"
        } else {
            &event.video_id
        };
        return Some(format!("it describes {described}, not the requested video"));
    }
    if event.sequence <= last_sequence {
        return Some(format!(
            "sequence {} did not advance past {last_sequence}",
            event.sequence
        ));
    }
    if !event.current_time.is_finite()
        || event.current_time < 0.0
        || !event.duration.is_finite()
        || event.duration < 0.0
    {
        return Some("it reported an impossible position or duration".to_owned());
    }
    if event
        .sampled_at
        .is_some_and(|sampled_at| !sampled_at.is_finite() || sampled_at < 0.0)
    {
        return Some("it reported an impossible sample time".to_owned());
    }
    if !event.volume.is_finite() || !(0.0..=1.0).contains(&event.volume) {
        return Some("it reported an impossible volume".to_owned());
    }
    None
}

/// Whether `video_id` is shaped like a YouTube video id: eleven characters of URL-safe base64.
///
/// Stricter than the Swift version on purpose. That one used Unicode `isLetter` and `isNumber`, so
/// it would accept eleven accented letters; a video id is ASCII by construction, and a guard that
/// sits in front of a URL the host builds should not be more generous than the thing it guards.
pub fn is_valid_video_id(video_id: &str) -> bool {
    video_id.len() == 11
        && video_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Encodes a string as a JavaScript string literal, so an injected value can never terminate the
/// literal or inject code.
pub fn js_string_literal(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

/// Turns the official page's Automix off, reporting what it found.
///
/// With Automix on, YouTube Music fades into a track of its own choosing some seconds before the
/// requested one ends. The observer then sees another video, the page is paused, and the queue
/// moves on -- having cut the song's last seconds. With it off, the page plays the track through
/// and reports its end, and the shell's queue decides what follows. The switch sits in the page's
/// Up Next tab, which renders after the player, so a host runs this until it answers something
/// other than `absent`, for a few seconds. It answers `absent`, `off`, `turned off` or `still on`.
pub const AUTOMIX_OFF_SCRIPT: &str = r#"(() => {
  const toggle = document.getElementById('automix');
  if (!toggle || typeof toggle.checked !== 'boolean') return 'absent';
  if (!toggle.checked) return 'off';
  toggle.click();
  return toggle.checked ? 'still on' : 'turned off';
})()"#;

/// How many times, half a second apart, a host looks for the Automix switch after a load.
pub const AUTOMIX_ATTEMPTS: u32 = 40;

/// Sets the official page's Song/Video switch to Song, reporting what it found.
///
/// A song that has both an audio version and a music video plays whichever the page's switch
/// prefers, and the page swaps the requested id for the other version before it starts. With the
/// switch on Video, a song chosen from a search was swapped for its music video, and the video
/// could be swapped back again, which the shells took for a refusal. Goosic plays the song, as
/// the web app does when Song is chosen, so a host runs this after each load until it answers
/// `song`, `switched` or `no song version`, for a few seconds. The switch is disabled when a
/// track has only one version, and a video with no song version keeps playing as a video.
///
/// It answers `absent`, `song`, `switched`, `pending` or `no song version`.
pub const SONG_VERSION_SCRIPT: &str = r#"(() => {
  const toggle = document.querySelector('ytmusic-av-toggle');
  const song = toggle?.querySelector('.song-button');
  if (!song) return 'absent';
  if (song.getAttribute('aria-pressed') === 'true') return 'song';
  if (toggle.hasAttribute('toggle-disabled')) return 'no song version';
  song.click();
  return song.getAttribute('aria-pressed') === 'true' ? 'switched' : 'pending';
})()"#;

/// Whether a host stops running [`SONG_VERSION_SCRIPT`] after this answer.
pub fn song_version_settled(answer: &str) -> bool {
    matches!(answer, "song" | "switched" | "no song version")
}

/// How many times, half a second apart, a host runs [`SONG_VERSION_SCRIPT`] after a load.
pub const SONG_VERSION_ATTEMPTS: u32 = 20;

/// Picks the media element that is actually playing, rather than whichever audio or video tag
/// came first in the page: YouTube Music can keep a paused element while it swaps in the one
/// carrying the next track or an advertisement. An expression; the observer below uses the same
/// choice, and a host evaluates this one when it acts on the element directly.
pub const ACTIVE_MEDIA_ELEMENT_SCRIPT: &str = r#"(() => {
  const candidates = Array.from(document.querySelectorAll('audio, video'));
  return candidates.find(candidate => !candidate.paused && !candidate.ended && candidate.readyState > 0)
    ?? candidates.find(candidate => !candidate.ended && candidate.readyState > 0)
    ?? candidates[0]
    ?? null;
})()"#;

/// The `play()` rejections worth asking again, a moment later.
///
/// `AbortError` is the page interrupting the request: YouTube Music swaps the element's source,
/// or pauses it while it attaches the next stream, and WebKit cancels the pending play. The
/// element is fine and the next request usually succeeds. `NotSupportedError` is the same race
/// seen from the other side -- the element has no source attached yet. `NotAllowedError` is the
/// engine's autoplay policy and is not retried: asking again cannot change the answer.
pub const PLAY_RETRYABLE_ERRORS: [&str; 2] = ["AbortError", "NotSupportedError"];

/// How many times the play script asks the media element to play before it reports a failure.
pub const PLAY_ATTEMPTS: u32 = 4;

/// Milliseconds the play script waits between attempts.
pub const PLAY_RETRY_DELAY_MS: u32 = 400;

/// Whether a `play()` rejection named `name` is worth asking again; see [`PLAY_RETRYABLE_ERRORS`].
pub fn play_error_is_retryable(name: &str) -> bool {
    PLAY_RETRYABLE_ERRORS.contains(&name)
}

/// Asks the page's active media element to play, and says how that went.
///
/// An expression that evaluates to a promise of `played`, `no-media`, `superseded` or
/// `failed:<ErrorName>`; it also leaves that answer in `window.goosicPlayOutcome`, for a host
/// whose engine cannot wait for a promise (see [`PLAY_OUTCOME_SCRIPT`]). A rejection named in
/// [`PLAY_RETRYABLE_ERRORS`] is asked again up to [`PLAY_ATTEMPTS`] times. Each request takes a
/// number, and a retry stops as soon as a newer play or a pause ([`PAUSE_SCRIPT`]) has been made,
/// so a pause pressed during the retries is never overridden by one of them.
///
/// Before this, a host fired `play()` once. When the page interrupted it, the rejection was
/// either ignored or reported without its name, the request was dropped, and the track sat
/// silent with nothing in the log to say why.
///
/// `answer_prompt` is for a play the listener pressed: it also answers YouTube Music's "still
/// listening?" prompt, which otherwise pauses the track again. A play the host makes on its own
/// never answers it.
pub fn play_script(answer_prompt: bool) -> String {
    let retryable = serde_json::to_string(&PLAY_RETRYABLE_ERRORS).unwrap_or_else(|_| "[]".into());
    format!(
        r#"(async () => {{
  const answerPrompt = {answer_prompt};
  const retryable = {retryable};
  const request = (window.goosicPlayRequest || 0) + 1;
  window.goosicPlayRequest = request;
  if (answerPrompt) {{
    const prompt = document.querySelector('ytmusic-you-there-renderer');
    prompt?.querySelector('button, yt-button-renderer, tp-yt-paper-button')?.click();
  }}
  let outcome = 'no-media';
  for (let attempt = 0; attempt < {PLAY_ATTEMPTS}; attempt++) {{
    if (window.goosicPlayRequest !== request) {{ outcome = 'superseded'; break; }}
    const media = {ACTIVE_MEDIA_ELEMENT_SCRIPT};
    if (!media) {{ outcome = 'no-media'; break; }}
    try {{
      await media.play();
      outcome = 'played';
      break;
    }} catch (error) {{
      const name = String((error && error.name) || '').replace(/[^A-Za-z]/g, '').slice(0, 40) || 'Error';
      outcome = 'failed:' + name;
      if (!retryable.includes(name)) break;
      await new Promise(resolve => setTimeout(resolve, {PLAY_RETRY_DELAY_MS}));
    }}
  }}
  window.goosicPlayOutcome = outcome;
  return outcome;
}})()"#
    )
}

/// Reads and clears what the last [`play_script`] concluded, or `pending` while it is still
/// trying. For a host whose script call returns before a promise settles.
pub const PLAY_OUTCOME_SCRIPT: &str = r#"(() => {
  const outcome = window.goosicPlayOutcome;
  window.goosicPlayOutcome = undefined;
  return typeof outcome === 'string' ? outcome : 'pending';
})()"#;

/// Pauses the page's active media element, answering `paused` or `no-media`. It also ends the
/// retries of any play request still in flight, so they cannot undo the pause.
pub const PAUSE_SCRIPT: &str = concat!(
    "(() => {\n  window.goosicPlayRequest = (window.goosicPlayRequest || 0) + 1;\n  const media = ",
    r#"(() => {
  const candidates = Array.from(document.querySelectorAll('audio, video'));
  return candidates.find(candidate => !candidate.paused && !candidate.ended && candidate.readyState > 0)
    ?? candidates.find(candidate => !candidate.ended && candidate.readyState > 0)
    ?? candidates[0]
    ?? null;
})()"#,
    ";\n  if (!media) return 'no-media';\n  media.pause();\n  return 'paused';\n})()"
);

/// Whether the page is showing YouTube Music's "still listening?" prompt, which pauses the track
/// until someone answers it. Answers `true` or `false`; a host checks when playing turns to
/// paused without the listener asking, so the pause is explained rather than mysterious.
pub const IDLE_PROMPT_SCRIPT: &str = r#"(() => {
  const prompt = document.querySelector('ytmusic-you-there-renderer');
  return !!prompt && prompt.offsetParent !== null;
})()"#;

/// The per-load page observer.
///
/// Identity is injected rather than read from the URL: the official app rewrites its own location
/// and drops query items it does not recognise. The video id is still read live, so that a
/// client-side navigation to a different track is reported honestly and rejected.
pub fn observer_script(token: &str, generation: u64, video_id: &str) -> String {
    format!(
        "(() => {{\n  const token = {};\n  const generation = {generation};\n  const requestedVideoId = {};\n{OBSERVER_BODY}",
        js_string_literal(token),
        js_string_literal(video_id),
    )
}

const OBSERVER_BODY: &str = r#"  let sequence = 0;
  let media;
  const activeMedia = () => {
    const candidates = Array.from(document.querySelectorAll('audio, video'));
    return candidates.find(candidate => !candidate.paused && !candidate.ended && candidate.readyState > 0)
      ?? candidates.find(candidate => !candidate.ended && candidate.readyState > 0)
      ?? candidates[0]
      ?? null;
  };
  const currentVideoId = () =>
    new URLSearchParams(window.location.search).get('v') || requestedVideoId;
  const isAd = () => Boolean(document.querySelector(
    '.ad-showing, .ad-interrupting'
  ));
  // Every element that becomes the active one gets the listeners once. The interval
  // below can switch to an element already in the page, and install() then saw no
  // change and never listened to it, so its waiting and seeking went unreported.
  const listened = new WeakSet();
  const listen = (element) => {
    if (!element || listened.has(element)) return;
    listened.add(element);
    ['play','pause','ended','timeupdate','durationchange','loadedmetadata','volumechange','seeked',
     'waiting','playing','seeking','stalled','canplay']
      .forEach(name => element.addEventListener(name, send, { passive: true }));
  };
  const send = () => {
    media = activeMedia();
    listen(media);
    if (!media || !window.webkit?.messageHandlers?.goosicBridge) return;
    const actualVideoId = currentVideoId();
    const advertisement = isAd();
    if (actualVideoId !== requestedVideoId && !advertisement && !media.paused) {
      // Stop the app's own "up next" immediately rather than letting an unrequested
      // content track play while the native side is still being told about it. A
      // pre-roll advertisement is allowed to finish before queue takeover.
      try { media.pause(); } catch (error) { /* the native side is told regardless */ }
    }
    // Read the clock beside the position so the pair describes one instant.
    const sampledAt = Date.now();
    const currentTime =
      Number.isFinite(media.currentTime) && media.currentTime >= 0 ? media.currentTime : 0;
    const duration =
      Number.isFinite(media.duration) && media.duration >= 0 ? media.duration : 0;
    const state = media.ended ? 'ended' : media.paused ? 'paused' : 'playing';
    const volume = Number.isFinite(media.volume) ? Math.min(Math.max(media.volume, 0), 1) : 1;
    // Not paused and not ended, yet unable to advance: a seek in flight or too little data.
    const buffering = !media.paused && !media.ended && (media.seeking || media.readyState < 3);
    window.webkit.messageHandlers.goosicBridge.postMessage({
      version: 2, token, generation,
      // Ads belong to the active official load even if the page has already changed its
      // content route. Defer exposing a mismatched id until non-ad content appears.
      videoId: advertisement ? requestedVideoId : actualVideoId,
      sequence: ++sequence, state, currentTime, duration,
      isAdvertisement: advertisement, volume, muted: Boolean(media.muted),
      buffering, sampledAt
    });
  };
  const install = () => {
    const next = activeMedia();
    listen(next);
    if (next === media) return;
    media = next;
    if (!media) return;
    send();
  };
  install();
  new MutationObserver(install).observe(document.documentElement, {
    childList: true, subtree: true
  });
  window.setInterval(send, 500);
})();
"#;

/// Clears the page's Media Session metadata and action handlers so the operating system has one
/// owner of its media controls: the shell's adapter. The script carries no Goosic state, URLs, or
/// credentials.
///
/// It is enough only where the engine's own media session can also be switched off, as WebView2's
/// can with `--disable-features=MediaSessionService`. WebKit publishes a Now Playing player for
/// any playing page whatever the page does, so the Mac does not use this script: it locks the
/// page out and publishes through that player instead (`WebKitNowPlaying` in the Swift shell).
pub const MEDIA_SESSION_GUARD_SCRIPT: &str = r#"(() => {
  const descriptor = (object, name) => {
    for (let current = object; current; current = Object.getPrototypeOf(current)) {
      const found = Object.getOwnPropertyDescriptor(current, name);
      if (found) return found;
    }
    return null;
  };
  const clear = () => {
    try {
      const session = navigator.mediaSession;
      if (!session) return;
      // Prefer a write-time guard. Some WebKit builds expose these members only on the
      // prototype, so every operation remains best-effort and the periodic clear below is
      // retained as a fallback.
      if (!session.__goosicMediaSessionGuard) {
        const metadata = descriptor(session, 'metadata');
        if (metadata?.set) {
          try { Object.defineProperty(session, 'metadata', {
            configurable: false, enumerable: metadata.enumerable,
            get: () => null, set: () => { try { metadata.set.call(session, null); } catch (_) {} }
          }); } catch (_) {}
        }
        const playbackState = descriptor(session, 'playbackState');
        if (playbackState?.set) {
          try { Object.defineProperty(session, 'playbackState', {
            configurable: false, enumerable: playbackState.enumerable,
            get: () => 'none', set: () => { try { playbackState.set.call(session, 'none'); } catch (_) {} }
          }); } catch (_) {}
        }
        const originalActionHandler = session.setActionHandler;
        if (typeof originalActionHandler === 'function') {
          try { Object.defineProperty(session, 'setActionHandler', {
            configurable: false, writable: false,
            value: (action, handler) => originalActionHandler.call(session, action, null)
          }); } catch (_) {}
        }
        try { Object.defineProperty(session, '__goosicMediaSessionGuard', { value: true }); } catch (_) {}
      }
      session.metadata = null;
      try { session.playbackState = 'none'; } catch (_) {}
      ['play', 'pause', 'seekbackward', 'seekforward', 'previoustrack', 'nexttrack', 'stop']
        .forEach(action => { try { session.setActionHandler(action, null); } catch (_) {} });
    } catch (_) {}
  };
  clear();
  window.setInterval(clear, 750);
})();
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_observer_chooses_media_as_the_standalone_picker_does() {
        let script = observer_script("t", 1, "v");
        for line in ACTIVE_MEDIA_ELEMENT_SCRIPT.lines().skip(1).take(5) {
            assert!(script.contains(line.trim()), "observer lacks {line}");
        }
    }

    #[test]
    fn play_and_pause_choose_media_as_the_standalone_picker_does() {
        let play = play_script(false);
        assert!(play.contains(ACTIVE_MEDIA_ELEMENT_SCRIPT));
        assert!(PAUSE_SCRIPT.contains(ACTIVE_MEDIA_ELEMENT_SCRIPT));
    }

    #[test]
    fn the_play_script_retries_exactly_the_retryable_rejections() {
        let play = play_script(false);
        assert!(play.contains(r#"const retryable = ["AbortError","NotSupportedError"];"#));
        assert!(play.contains(&format!("attempt < {PLAY_ATTEMPTS}")));
        assert!(play_error_is_retryable("AbortError"));
        assert!(play_error_is_retryable("NotSupportedError"));
        assert!(!play_error_is_retryable("NotAllowedError"));
        assert!(!play_error_is_retryable(""));
        for answer in ["'played'", "'no-media'", "'superseded'", "'failed:'"] {
            assert!(play.contains(answer), "{answer}");
        }
        assert!(play.contains("window.goosicPlayOutcome = outcome"));
        assert!(PLAY_OUTCOME_SCRIPT.contains("window.goosicPlayOutcome = undefined"));
    }

    #[test]
    fn only_a_listener_play_answers_the_still_listening_prompt() {
        assert!(play_script(true).contains("const answerPrompt = true;"));
        assert!(play_script(false).contains("const answerPrompt = false;"));
        assert!(IDLE_PROMPT_SCRIPT.contains("ytmusic-you-there-renderer"));
        assert!(
            !IDLE_PROMPT_SCRIPT.contains("click"),
            "noticing never answers it"
        );
    }

    #[test]
    fn a_pause_ends_the_retries_of_a_play_in_flight() {
        assert!(
            PAUSE_SCRIPT.contains("window.goosicPlayRequest = (window.goosicPlayRequest || 0) + 1")
        );
        assert!(play_script(false).contains("if (window.goosicPlayRequest !== request)"));
        for script in [play_script(true), PAUSE_SCRIPT.to_owned()] {
            assert!(!script.contains("location"), "it never navigates");
        }
    }

    #[test]
    fn automix_script_only_touches_the_automix_switch_and_says_what_it_did() {
        assert!(AUTOMIX_OFF_SCRIPT.contains("getElementById('automix')"));
        for answer in ["'absent'", "'off'", "'turned off'", "'still on'"] {
            assert!(AUTOMIX_OFF_SCRIPT.contains(answer), "{answer}");
        }
        assert!(
            !AUTOMIX_OFF_SCRIPT.contains("location"),
            "it never navigates"
        );
    }

    #[test]
    fn song_version_script_only_presses_song_and_says_what_it_did() {
        assert!(SONG_VERSION_SCRIPT.contains("ytmusic-av-toggle"));
        assert!(SONG_VERSION_SCRIPT.contains(".song-button"));
        assert!(
            !SONG_VERSION_SCRIPT.contains("video-button"),
            "it never picks the video"
        );
        assert!(
            !SONG_VERSION_SCRIPT.contains("location"),
            "it never navigates"
        );
        for answer in [
            "'absent'",
            "'song'",
            "'switched'",
            "'pending'",
            "'no song version'",
        ] {
            assert!(SONG_VERSION_SCRIPT.contains(answer), "{answer}");
        }
    }

    #[test]
    fn a_host_keeps_trying_only_until_the_switch_has_answered() {
        for answer in ["song", "switched", "no song version"] {
            assert!(song_version_settled(answer), "{answer}");
        }
        for answer in ["absent", "pending", ""] {
            assert!(!song_version_settled(answer), "{answer}");
        }
    }

    /// Exactly the shape `observer_script` posts.
    fn payload(token: &str, generation: u64, sequence: u64) -> String {
        format!(
            r#"{{"version":2,"token":"{token}","generation":{generation},"videoId":"dQw4w9WgXcQ",
               "sequence":{sequence},"state":"playing","currentTime":12.5,"duration":214,
               "isAdvertisement":false,"volume":0.8,"muted":false,
               "buffering":false,"sampledAt":1700000000000.0}}"#
        )
    }

    fn decoded(body: &str) -> BridgeEvent {
        parse_event(body.as_bytes()).expect("the observer payload must decode")
    }

    fn reason(event: &BridgeEvent, last_sequence: u64) -> Option<String> {
        rejection_reason(
            event,
            Some("token"),
            Some(7),
            Some("dQw4w9WgXcQ"),
            last_sequence,
        )
    }

    #[test]
    fn the_observer_payload_decodes_into_the_event_the_hosts_expect() {
        let event = decoded(&payload("token", 7, 1));
        assert_eq!(event.version, 2);
        // The JavaScript writes `videoId`; the mapping is the contract.
        assert_eq!(event.video_id, "dQw4w9WgXcQ");
        assert_eq!(event.generation, 7);
        assert_eq!(event.current_time, 12.5);
        assert!(!event.muted);
        assert_eq!(event.buffering, Some(false));
        assert_eq!(event.sampled_at, Some(1_700_000_000_000.0));
    }

    #[test]
    fn an_older_observer_without_the_new_fields_still_decodes() {
        let body = r#"{"version":2,"token":"token","generation":7,"videoId":"dQw4w9WgXcQ",
            "sequence":1,"state":"playing","currentTime":12.5,"duration":214,
            "isAdvertisement":false,"volume":0.8,"muted":false}"#;
        let event = decoded(body);
        assert_eq!(event.buffering, None);
        assert_eq!(event.sampled_at, None);
        assert_eq!(reason(&event, 0), None);
    }

    #[test]
    fn buffering_decodes_the_same_as_the_swift_copy() {
        let body = |value: &str| {
            format!(
                r#"{{"version":2,"token":"token","generation":7,"videoId":"dQw4w9WgXcQ",
                "sequence":1,"state":"playing","currentTime":12.5,"duration":214,
                "isAdvertisement":false,"volume":0.8,"muted":false,"buffering":{value}}}"#
            )
        };
        assert_eq!(decoded(&body("true")).buffering, Some(true));
        assert_eq!(decoded(&body("false")).buffering, Some(false));
        assert_eq!(decoded(&body("null")).buffering, None);
    }

    #[test]
    fn a_non_finite_or_negative_sample_time_is_refused() {
        let good = decoded(&payload("token", 7, 1));
        for bad in [-1.0, f64::NAN, f64::INFINITY] {
            let event = BridgeEvent {
                sampled_at: Some(bad),
                ..good.clone()
            };
            assert!(reason(&event, 0).unwrap().contains("sample time"), "{bad}");
        }
    }

    #[test]
    fn the_observer_reports_buffering_and_when_it_sampled() {
        let script = observer_script("t", 1, "v");
        assert!(script.contains("media.seeking || media.readyState < 3"));
        assert!(script.contains("const sampledAt = Date.now();"));
        assert!(script.contains("buffering, sampledAt"));
        for name in [
            "'waiting'",
            "'playing'",
            "'seeking'",
            "'stalled'",
            "'canplay'",
        ] {
            assert!(script.contains(name), "{name}");
        }
    }

    #[test]
    fn an_oversized_body_is_refused_before_it_is_parsed() {
        let padded = format!("{}{}", payload("token", 7, 1), " ".repeat(MAX_BODY_BYTES));
        assert_eq!(parse_event(padded.as_bytes()), None);
    }

    #[test]
    fn an_event_matching_the_active_load_is_accepted() {
        assert_eq!(reason(&decoded(&payload("token", 7, 1)), 0), None);
    }

    #[test]
    fn an_event_from_a_superseded_document_is_refused() {
        assert_eq!(
            reason(&decoded(&payload("stale", 7, 1)), 0).as_deref(),
            Some("it came from a superseded document")
        );
    }

    #[test]
    fn an_event_carrying_another_lease_is_refused() {
        assert_eq!(
            reason(&decoded(&payload("token", 6, 1)), 0).as_deref(),
            Some("generation 6 is not the active lease")
        );
    }

    #[test]
    fn a_sequence_that_did_not_advance_is_refused() {
        assert_eq!(
            reason(&decoded(&payload("token", 7, 4)), 4).as_deref(),
            Some("sequence 4 did not advance past 4")
        );
    }

    #[test]
    fn impossible_numbers_and_foreign_versions_are_refused() {
        let good = decoded(&payload("token", 7, 1));
        let refused = |event: BridgeEvent| reason(&event, 0);
        assert!(refused(BridgeEvent {
            version: 1,
            ..good.clone()
        })
        .unwrap()
        .contains("version 1"));
        assert!(refused(BridgeEvent {
            volume: 1.5,
            ..good.clone()
        })
        .unwrap()
        .contains("volume"));
        assert!(refused(BridgeEvent {
            current_time: -1.0,
            ..good.clone()
        })
        .unwrap()
        .contains("position"));
        assert!(refused(BridgeEvent {
            video_id: String::new(),
            ..good.clone()
        })
        .unwrap()
        .contains("no video"));
        assert!(
            rejection_reason(&good, None, Some(7), Some("dQw4w9WgXcQ"), 0).is_some(),
            "no active load means nothing is expected"
        );
    }

    #[test]
    fn video_ids_are_eleven_url_safe_characters() {
        assert!(is_valid_video_id("dQw4w9WgXcQ"));
        assert!(is_valid_video_id("qXI87eMP-bs"));
        assert!(is_valid_video_id("abc_def-GHI"));
        assert!(!is_valid_video_id("dQw4w9WgXc"), "too short");
        assert!(!is_valid_video_id("dQw4w9WgXcQQ"), "too long");
        assert!(!is_valid_video_id("dQw4w9WgX/Q"), "a path separator");
        assert!(!is_valid_video_id("dQw4w9WgX&Q"), "a query separator");
        assert!(!is_valid_video_id("ééééééééééé"), "not ASCII");
    }

    /// The observer only ever posts to a handler it can see, and on Linux that handler lives in a
    /// script world the page cannot reach. Both sides have to agree on the name for the isolation
    /// to mean anything.
    #[test]
    fn the_observer_posts_to_the_handler_name_every_host_registers() {
        let script = observer_script("t", 1, "v");
        assert!(script.contains(&format!(
            "window.webkit.messageHandlers.{HANDLER_NAME}.postMessage"
        )));
    }

    #[test]
    fn the_observer_carries_the_identity_of_its_own_load() {
        let script = observer_script("abc", 42, "xyz");
        assert!(script.contains("const generation = 42;"));
        assert!(script.contains("\"abc\""));
        assert!(script.contains("\"xyz\""));
    }

    #[test]
    fn an_injected_value_cannot_escape_its_literal() {
        let script = observer_script("\"; alert(1); \"", 1, "v");
        assert!(script.contains(r#"const token = "\"; alert(1); \"";"#));
    }

    #[test]
    fn the_media_session_guard_clears_metadata_and_handlers() {
        let script = MEDIA_SESSION_GUARD_SCRIPT;
        assert!(script.contains("session.metadata = null"));
        assert!(script.contains("session.playbackState = 'none'"));
        assert!(script.contains("Object.defineProperty(session, 'setActionHandler'"));
        assert!(script.contains("setActionHandler(action, null)"));
    }

    #[test]
    fn the_guest_profile_identity_is_the_one_the_hosts_already_use() {
        assert_eq!(
            GUEST_PROFILE_ID.hyphenated().to_string().to_uppercase(),
            "8E4CA2CD-373A-46E3-A5B0-9A2A7B3B5084"
        );
    }
}

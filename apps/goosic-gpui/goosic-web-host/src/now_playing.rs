//! The Mac's Now Playing and media keys, through the player page's own Media Session.
//!
//! WebKit registers a Now Playing player for any page that plays and offers no way to turn that
//! off, so a second one of Goosic's would show the song twice and the keys would go to whichever
//! started last. There is therefore one, WebKit's, and Goosic decides what it shows and does. The
//! page's own writes to `navigator.mediaSession` are locked out in the page's world. Goosic writes
//! from an isolated world the page's scripts cannot see, and its handlers post to a message handler
//! that exists only there. This is the SwiftUI shell's `WebKitNowPlaying`, moved to the process
//! that holds the page.
//!
//! A command that arrives is a request: the shell checks it against `CommandAvailability` before
//! anything acts on it.

use goosic_shell_support::login::is_exact_completion_origin;
use goosic_web_host::protocol::{MediaCommand, Shown};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString};
use objc2_web_kit::{
    WKContentWorld, WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKUserScript,
    WKUserScriptInjectionTime,
};
use wry::WebViewExtMacOS;

const WORLD: &str = "goosicNowPlaying";
const HANDLER: &str = "goosicMediaCommand";
/// A longer message is refused before it is read.
const MAX_COMMAND_BYTES: usize = 256;

/// Runs in the page's world before its own scripts, and makes its writes do nothing. It never
/// writes to the session itself: both worlds share the one underneath, so that would erase what
/// the isolated world set.
const PAGE_LOCK: &str = r#"(() => {
  try {
    const session = navigator.mediaSession;
    if (!session) return;
    const lock = (name, value) => {
      try { Object.defineProperty(session, name, {
        configurable: false, enumerable: true, get: () => value, set: () => {}
      }); } catch (_) {}
    };
    lock('metadata', null);
    lock('playbackState', 'none');
    ['setActionHandler', 'setPositionState', 'setMicrophoneActive', 'setCameraActive']
      .forEach(name => {
        try { Object.defineProperty(session, name, {
          configurable: false, writable: false, value: () => {}
        }); } catch (_) {}
      });
  } catch (_) {}
})();"#;

/// Runs in the isolated world. Play, Pause and Stop are relayed from the first moment, because an
/// action with no handler is one WebKit performs on the media itself, behind Goosic's back.
const ISOLATED: &str = r#"(() => {
  const session = navigator.mediaSession;
  if (!session || globalThis.goosicNowPlaying) return;
  const post = message => {
    try { globalThis.webkit.messageHandlers.goosicMediaCommand.postMessage(JSON.stringify(message)); } catch (_) {}
  };
  const finite = value => typeof value === 'number' && Number.isFinite(value);
  const relays = {
    play: () => post({ command: 'play' }),
    pause: () => post({ command: 'pause' }),
    stop: () => post({ command: 'stop' }),
    nexttrack: () => post({ command: 'next' }),
    previoustrack: () => post({ command: 'previous' }),
    seekto: details => {
      if (details && finite(details.seekTime)) post({ command: 'seekTo', position: details.seekTime });
    },
    seekbackward: details => {
      post({ command: 'seekBy', offset: -(details && finite(details.seekOffset) ? details.seekOffset : 10) });
    },
    seekforward: details => {
      post({ command: 'seekBy', offset: details && finite(details.seekOffset) ? details.seekOffset : 10 });
    }
  };
  const set = (action, handler) => { try { session.setActionHandler(action, handler); } catch (_) {} };
  const always = ['play', 'pause', 'stop'];
  const optional = ['nexttrack', 'previoustrack', 'seekto', 'seekbackward', 'seekforward'];
  always.forEach(action => set(action, relays[action]));
  optional.forEach(action => set(action, null));
  Object.defineProperty(globalThis, 'goosicNowPlaying', { value: Object.freeze({
    apply(shown) {
      try {
        session.metadata = shown ? new MediaMetadata({
          title: shown.title, artist: shown.artist, album: shown.album,
          artwork: shown.artwork ? [{ src: shown.artwork }] : []
        }) : null;
      } catch (_) {}
      try { session.playbackState = shown ? shown.state : 'none'; } catch (_) {}
      try {
        if (shown && shown.duration > 0) {
          session.setPositionState({
            duration: shown.duration, playbackRate: 1,
            position: Math.min(Math.max(shown.position, 0), shown.duration)
          });
        } else {
          session.setPositionState();
        }
      } catch (_) {}
      const offered = {
        nexttrack: shown?.next, previoustrack: shown?.previous,
        seekto: shown?.seek, seekbackward: shown?.seek, seekforward: shown?.seek
      };
      always.forEach(action => set(action, relays[action]));
      optional.forEach(action => set(action, offered[action] ? relays[action] : null));
      return 'applied';
    }
  }) });
})();"#;

struct Ivars {
    heard: Box<dyn Fn(MediaCommand)>,
}

define_class!(
    // SAFETY: NSObject asks nothing of a subclass, and `Handler` has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Handler;

    unsafe impl NSObjectProtocol for Handler {}

    unsafe impl WKScriptMessageHandler for Handler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn received(&self, _: &WKUserContentController, message: &WKScriptMessage) {
            // SAFETY: WebKit's own message, on the main thread.
            let (frame, body) = unsafe { (message.frameInfo(), message.body()) };
            let origin = unsafe { frame.securityOrigin() };
            let (scheme, host, port) = unsafe { (origin.protocol(), origin.host(), origin.port()) };
            let trusted = unsafe { frame.isMainFrame() }
                && (port == 0 || port == 443)
                && is_exact_completion_origin(&format!("{scheme}://{host}/"));
            let command = body.downcast_ref::<NSString>().filter(|_| trusted);
            if let Some(command) = command.and_then(|text| parse(&text.to_string())) {
                (self.ivars().heard)(command);
            }
        }
    }
);

/// Takes only what the isolated script posts, and a finite number where one belongs.
fn parse(body: &str) -> Option<MediaCommand> {
    if body.len() > MAX_COMMAND_BYTES {
        return None;
    }
    serde_json::from_str(body).ok()
}

/// Gives a page that has not loaded anything yet to Goosic's Now Playing.
pub fn install(view: &wry::WebView, heard: impl Fn(MediaCommand) + 'static) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let manager = view.manager();
    let handler = Handler::alloc(main).set_ivars(Ivars {
        heard: Box::new(heard),
    });
    // SAFETY: NSObject's own initialiser.
    let handler: Retained<Handler> = unsafe { msg_send![super(handler), init] };
    let at = WKUserScriptInjectionTime::AtDocumentStart;
    // SAFETY: main-thread calls with values WebKit copies or retains.
    unsafe {
        let world = WKContentWorld::worldWithName(&NSString::from_str(WORLD), main);
        manager.addScriptMessageHandler_contentWorld_name(
            ProtocolObject::from_ref(&*handler),
            &world,
            &NSString::from_str(HANDLER),
        );
        manager.addUserScript(
            &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(main),
                &NSString::from_str(PAGE_LOCK),
                at,
                true,
            ),
        );
        manager.addUserScript(
            &WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(main),
                &NSString::from_str(ISOLATED),
                at,
                true,
                &world,
            ),
        );
    }
}

/// Shows `shown`, or nothing. `done` hears whether the page took it: one that has not run the
/// isolated script yet has to be told again.
pub fn show(view: &wry::WebView, shown: Option<&Shown>, done: impl Fn(bool) + 'static) {
    let (Some(main), Ok(state)) = (MainThreadMarker::new(), serde_json::to_string(&shown)) else {
        return;
    };
    let script = format!("globalThis.goosicNowPlaying?.apply({state}) ?? 'missing'");
    let done = block2::RcBlock::new(move |answer: *mut AnyObject, _: *mut NSError| {
        // SAFETY: a live object for the length of the call, or null.
        let answer =
            unsafe { answer.as_ref() }.and_then(|answer| answer.downcast_ref::<NSString>());
        done(answer.is_some_and(|answer| answer.to_string() == "applied"));
    });
    // SAFETY: a main-thread call. The state is JSON, which is a JavaScript literal.
    unsafe {
        let world = WKContentWorld::worldWithName(&NSString::from_str(WORLD), main);
        view.webview()
            .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(&script),
                None,
                &world,
                Some(&done),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_shapes_the_script_posts_are_commands() {
        assert_eq!(parse(r#"{"command":"play"}"#), Some(MediaCommand::Play {}));
        assert_eq!(
            parse(r#"{"command":"seekTo","position":12.5}"#),
            Some(MediaCommand::SeekTo { position: 12.5 })
        );
        assert_eq!(
            parse(r#"{"command":"seekBy","offset":-10}"#),
            Some(MediaCommand::SeekBy { offset: -10. })
        );
        for bad in [
            r#""play""#,
            r#"{"command":"skipAd"}"#,
            r#"{"command":"next","extra":1}"#,
            r#"{"command":"seekTo"}"#,
            r#"{"command":"seekTo","position":-1}"#,
            r#"{"command":"seekTo","position":"12"}"#,
            r#"{"command":"seekTo","position":true}"#,
            r#"{"command":"seekBy","offset":0}"#,
            r#"{"command":"seekBy","offset":99999}"#,
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        let long = format!(r#"{{"command":"{}"}}"#, "x".repeat(400));
        assert_eq!(parse(&long), None);
    }
}

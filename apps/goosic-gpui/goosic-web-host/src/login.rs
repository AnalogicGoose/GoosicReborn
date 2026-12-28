//! A login has its own web view and storage. No IPC handler is installed.
//! Only the main-document completion probe can return account metadata.
use crate::{profile::Profile, report, storage::Stage, UserEvent};
use goosic_shell_support::login::{self, is_allowed_login_url, is_exact_completion_origin};
use goosic_web_host::protocol::{Code, Event, LoginState, StagedAccount, Surface};
use std::{
    num::NonZeroU64,
    time::{Duration, Instant},
};
use tao::{
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    window::{Window, WindowBuilder, WindowId},
};
use uuid::Uuid;

const LOGIN: &str =
    "https://accounts.google.com/ServiceLogin?continue=https%3A%2F%2Fmusic.youtube.com";
const POLL: Duration = Duration::from_millis(500);
/// How long the engine may take to let go of a profile that is being kept, and how often to look.
const KEEPING: Duration = Duration::from_secs(20);
const RETRY: Duration = Duration::from_millis(100);

struct Browser {
    view: wry::WebView,
    window: Window,
    _profile: Profile,
}

pub struct Session {
    browser: Option<Browser>,
    stage: Stage,
    account: Uuid,
    request: NonZeroU64,
    next: Instant,
    deadline: Instant,
    polling: Option<Uuid>,
    /// Until when to go on trying to keep the profile, once the shell has asked for it.
    keeping: Option<Instant>,
}

pub enum Reply {
    Navigated(Uuid),
    Refused(Uuid),
    Probe(Uuid, Option<StagedAccount>),
}

fn failure(request: NonZeroU64, code: Code) {
    report(&Event::Error {
        code,
        request_id: Some(request),
    });
}

fn open_window(
    target: &EventLoopWindowTarget<UserEvent>,
    proxy: &EventLoopProxy<UserEvent>,
    stage: &Stage,
    page: &str,
) -> Option<Browser> {
    let window = WindowBuilder::new()
        .with_title("Sign in to YouTube Music")
        .with_inner_size(tao::dpi::LogicalSize::new(760., 720.))
        .with_visible(false)
        .build(target)
        .ok()?;
    let mut profile = Profile::staged(stage)?;
    let id = stage.id();
    let sender = proxy.clone();
    #[cfg(not(target_os = "macos"))]
    let builder = profile.builder().with_on_page_load_handler(move |_, _| {
        let _ = sender.send_event(UserEvent::Login(Reply::Navigated(id)));
    });
    // `wry` asks its navigation handler about every frame on a Mac without saying which, and
    // Google's page has frames of its own. The main document alone is judged, as it commits.
    #[cfg(target_os = "macos")]
    let builder =
        crate::with_user_agent(profile.builder()).with_on_page_load_handler(move |_, url| {
            let allowed = url == "about:blank" || is_allowed_login_url(&url);
            let _ = sender.send_event(UserEvent::Login(if allowed {
                Reply::Navigated(id)
            } else {
                Reply::Refused(id)
            }));
        });
    #[cfg(windows)]
    let builder = {
        // Preserve WebView2's default SmartScreen protection on the sign-in surface.
        use wry::WebViewBuilderExtWindows;
        builder.with_additional_browser_args("")
    };
    #[cfg(not(target_os = "macos"))]
    let sender = proxy.clone();
    #[cfg(not(target_os = "macos"))]
    let refused = move || {
        let _ = sender.send_event(UserEvent::Login(Reply::Refused(id)));
    };
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let view = builder
            .with_user_agent(crate::linux_user_agent())
            .build_gtk(window.default_vbox()?)
            .ok()?;
        crate::navigation::protect(&view, is_allowed_login_url, refused);
        view
    };
    #[cfg(target_os = "macos")]
    let view = builder.build(&window).ok()?;
    #[cfg(windows)]
    let view = builder
        .with_navigation_handler(move |url| {
            let allow = url == "about:blank" || is_allowed_login_url(&url);
            if !allow {
                refused();
            }
            allow
        })
        .build(&window)
        .ok()?;
    view.load_url(page).ok()?;
    window.set_visible(true);
    Some(Browser {
        view,
        window,
        _profile: profile,
    })
}

impl Session {
    pub fn begin(
        slot: &mut Option<Self>,
        request: NonZeroU64,
        target: &EventLoopWindowTarget<UserEvent>,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        if slot.is_some() {
            failure(request, Code::InvalidCommand);
            return;
        }
        *slot = dirs::data_local_dir().and_then(|base| {
            let stage = Stage::begin(&base).ok()?;
            let browser = open_window(target, proxy, &stage, LOGIN)?;
            let now = Instant::now();
            Some(Self {
                browser: Some(browser),
                stage,
                account: Uuid::new_v4(),
                request,
                next: now + POLL,
                deadline: now + login::COMPLETION_TIMEOUT,
                polling: None,
                keeping: None,
            })
        });
        if slot.is_none() {
            failure(request, Code::Unavailable);
        }
    }

    pub fn wake(&self) -> Instant {
        if let Some(until) = self.keeping {
            self.next.min(until)
        } else if self.browser.is_none() || self.polling.is_some() {
            self.deadline
        } else {
            self.next.min(self.deadline)
        }
    }

    /// Whether the sign-in window is on screen.
    #[cfg(target_os = "macos")]
    pub fn is_open(&self) -> bool {
        self.browser.is_some()
    }

    #[cfg(target_os = "macos")]
    pub fn focus(&self) {
        if let Some(browser) = &self.browser {
            browser.window.set_focus();
            let _ = browser.view.focus();
        }
    }

    pub fn owns(&self, id: WindowId) -> bool {
        self.browser.as_ref().is_some_and(|b| b.window.id() == id)
    }

    pub fn finish(slot: &mut Option<Self>, request: Option<NonZeroU64>, commit: bool) {
        let Some(active) = slot.as_mut() else {
            if let Some(id) = request {
                failure(id, Code::InvalidCommand);
            }
            return;
        };
        if request.is_some_and(|id| id != active.request)
            || (commit && (active.browser.is_some() || active.keeping.is_some()))
        {
            failure(request.unwrap_or(active.request), Code::InvalidCommand);
            return;
        }
        if commit {
            let now = Instant::now();
            active.keeping = Some(if now < active.deadline {
                now + KEEPING
            } else {
                now
            });
            Self::keep(slot);
        } else {
            Self::end(slot, LoginState::Cancelled);
        }
    }

    /// Tries to keep the profile. The window has only just closed, and WebView2's processes hold
    /// the store's files for a moment longer, so the first refusal is not the answer.
    fn keep(slot: &mut Option<Self>) {
        let Some(active) = slot.as_mut() else { return };
        let Some(until) = active.keeping else { return };
        let now = Instant::now();
        if now >= until {
            Self::end(slot, LoginState::Failed);
        } else if active.stage.promote().is_ok() {
            Self::end(slot, LoginState::SignedIn);
        } else {
            active.next = now + RETRY;
        }
    }

    fn end(slot: &mut Option<Self>, state: LoginState) {
        let Some(session) = slot.take() else { return };
        let request_id = session.request;
        #[cfg(target_os = "macos")]
        let abandoned = session.stage.id();
        drop(session);
        // The Mac's engine keeps the store itself, by the stage's identity.
        #[cfg(target_os = "macos")]
        if state != LoginState::SignedIn {
            crate::profile::erase(abandoned, |_| {});
        }
        report(&Event::Login { request_id, state });
    }

    pub fn tick(slot: &mut Option<Self>, proxy: &EventLoopProxy<UserEvent>) {
        let Some(active) = slot.as_mut() else { return };
        let now = Instant::now();
        if active.keeping.is_some() {
            if now >= active.next {
                Self::keep(slot);
            }
            return;
        }
        if now >= active.deadline {
            Self::finish(slot, None, false);
            return;
        }
        let Some(browser) = active.browser.as_ref() else {
            return;
        };
        if active.polling.is_some() || now < active.next {
            return;
        }
        active.next = now + POLL;
        let Ok(origin) = browser.view.url() else {
            return;
        };
        if !is_exact_completion_origin(&origin) {
            return;
        }
        let probe = Uuid::new_v4();
        active.polling = Some(probe);
        let account = active.account;
        let id = active.stage.id();
        let sender = proxy.clone();
        let script = probe_script();
        if browser
            .view
            .evaluate_script_with_callback(&script, move |raw| {
                let result = completion(account, id, &raw, &origin);
                let _ = sender.send_event(UserEvent::Login(Reply::Probe(probe, result)));
            })
            .is_err()
        {
            active.polling = None;
        }
    }

    pub fn receive(slot: &mut Option<Self>, reply: Reply) {
        let Some(active) = slot.as_mut() else { return };
        let Some(browser) = active.browser.as_ref() else {
            return;
        };
        let id = active.stage.id();
        match reply {
            Reply::Navigated(target) if target == id => {
                active.polling = None;
                active.deadline = Instant::now() + login::COMPLETION_TIMEOUT;
            }
            Reply::Refused(target) if target == id => {
                report(&Event::NavigationRefused {
                    surface: Surface::Login,
                });
                Self::finish(slot, None, false);
            }
            Reply::Probe(target, result) if active.polling == Some(target) => {
                active.polling = None;
                let Some(account) = result else { return };
                if Instant::now() >= active.deadline
                    || !browser
                        .view
                        .url()
                        .is_ok_and(|url| is_exact_completion_origin(&url))
                {
                    return;
                }
                active.browser = None;
                active.deadline = Instant::now() + login::COMPLETION_TIMEOUT;
                report(&Event::Staged {
                    request_id: active.request,
                    account,
                });
            }
            _ => {}
        }
    }
}

fn probe_script() -> String {
    let body = login::COMPLETION_SCRIPT;
    format!(
        r#"(() => {{
        if (window !== window.top || location.origin !== 'https://music.youtube.com') return '';
        const previous = window.goosicLoginProbe;
        if (previous?.pending) return '';
        if (previous?.value) return previous.value;
        const probe = {{pending:true}};
        window.goosicLoginProbe = probe;
        (async () => {{ {body}
        }})().then(value => {{probe.value = value;}}).catch(() => {{}}).finally(() => {{probe.pending=false;}});
        return '';
    }})()"#
    )
}

fn completion(account: Uuid, profile: Uuid, raw: &str, origin: &str) -> Option<StagedAccount> {
    if raw.len() > login::MAX_METADATA_BYTES * 2 {
        return None;
    }
    let text = serde_json::from_str::<String>(raw).ok()?;
    StagedAccount::from_completion(account, profile, text.as_bytes(), origin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bounded_official_completion_survives() {
        let account = Uuid::new_v4();
        let profile = Uuid::new_v4();
        let raw =
            serde_json::to_string(r#"{"displayName":"Example","channel":"@example"}"#).unwrap();
        let check = |value, origin| completion(account, profile, value, origin);
        assert!(check(&raw, "https://music.youtube.com/").is_some());
        assert!(check(&raw, "https://accounts.google.com/").is_none());
        assert!(check("null", "https://music.youtube.com/").is_none());
        assert!(check(
            &" ".repeat(login::MAX_METADATA_BYTES * 3),
            "https://music.youtube.com/"
        )
        .is_none());
    }

    #[test]
    #[ignore = "requires Node.js for the official completion script"]
    fn probe_checks_main_document_and_signed_in_marker() {
        let probe = probe_script();
        let js = format!(
            r#"
            const assert = require('node:assert/strict');
            const location = {{origin:'https://music.youtube.com'}};
            const window = {{ytcfg:{{get:() => true}}}};
            const document = {{querySelectorAll: () => [], querySelector: selector => selector.startsWith('#account-name')
                ? {{textContent:'Example'}} : selector.startsWith('#channel-handle')
                ? {{textContent:'@example'}} : null}};
            const poll = () => {probe};
            assert.equal(poll(),'');
            assert.equal(window.goosicLoginProbe,undefined);
            window.top=window;
            assert.equal(poll(),'');
            setImmediate(() => {{
                assert.equal(JSON.parse(poll()).displayName,'Example');
                location.origin='https://other.example';
                assert.equal(poll(),'');
            }});
        "#
        );
        assert!(std::process::Command::new("node")
            .arg("-e")
            .arg(js)
            .status()
            .unwrap()
            .success());
    }

    fn closed(stage: Stage) -> Session {
        let now = Instant::now();
        Session {
            browser: None,
            stage,
            account: Uuid::new_v4(),
            request: NonZeroU64::new(1).unwrap(),
            next: now,
            deadline: now + login::COMPLETION_TIMEOUT,
            polling: None,
            keeping: None,
        }
    }

    #[test]
    fn a_profile_that_cannot_be_kept_yet_is_tried_again_until_it_is_given_up() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        for released in [true, false] {
            let stage = Stage::begin(&base).unwrap();
            let (id, pending) = (stage.id(), stage.path());
            // Any refusal will do: this one is the same on every system.
            let obstacle = pending.with_file_name(id.to_string());
            std::fs::create_dir(&obstacle).unwrap();
            let mut slot = Some(closed(stage));
            let request = slot.as_ref().map(|session| session.request);
            Session::finish(&mut slot, request, true);
            let waiting = slot.as_mut().expect("one refusal does not end the sign-in");
            assert!(pending.exists());
            assert!(waiting.wake() <= Instant::now() + RETRY);
            waiting.next = Instant::now();
            if released {
                std::fs::remove_dir(&obstacle).unwrap();
            } else {
                waiting.keeping = Some(Instant::now());
            }
            Session::keep(&mut slot);
            assert!(slot.is_none() && !pending.exists());
            assert!(obstacle.exists());
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    /// WebView2's processes hold the store's files for a moment after the window closes, and Windows
    /// will not rename a folder with open files. Every sign-in commits inside that moment.
    #[cfg(windows)]
    #[test]
    fn a_sign_in_is_kept_although_the_engine_is_still_closing() {
        use tao::{
            event::Event as Happened,
            event_loop::{ControlFlow, EventLoopBuilder},
            platform::{run_return::EventLoopExtRunReturn, windows::EventLoopBuilderExtWindows},
        };
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let request = NonZeroU64::new(1).unwrap();
        let mut events = EventLoopBuilder::<UserEvent>::with_user_event()
            .with_any_thread(true)
            .build();
        let proxy = events.create_proxy();
        let stage = Stage::begin(&base).unwrap();
        let (id, pending) = (stage.id(), stage.path());
        let browser = open_window(&events, &proxy, &stage, "about:blank").unwrap();
        let start = Instant::now();
        let mut slot = Some(Session {
            browser: Some(browser),
            stage,
            account: Uuid::new_v4(),
            request,
            next: start,
            deadline: start + login::COMPLETION_TIMEOUT,
            polling: None,
            keeping: None,
        });
        events.run_return(|event, _, flow| {
            *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(20));
            let Some(session) = slot.as_mut() else {
                *flow = ControlFlow::Exit;
                return;
            };
            match event {
                Happened::UserEvent(UserEvent::Login(Reply::Navigated(_)))
                    if session.browser.is_some() =>
                {
                    assert!(pending.join("EBWebView").is_dir());
                    session.browser = None;
                    Session::finish(&mut slot, Some(request), true);
                }
                Happened::MainEventsCleared => Session::tick(&mut slot, &proxy),
                _ => {}
            }
            assert!(start.elapsed() < Duration::from_secs(60));
        });
        assert!(crate::storage::exists(&base, id), "the sign-in was lost");
        assert!(!pending.exists());
        let _ = std::fs::remove_dir_all(base);
    }
}

//! The active account's own reader: one hidden YouTube Music page in the account's profile, on
//! which the shared reader program answers the shell's reads and named changes.
//!
//! The program is the Swift shell's `PersonalCatalog.js`, ported from the previous Goosic under
//! GPL-3.0 and compiled in from its one copy. The cookies it signs a request with are read inside
//! the document and never leave it. What comes back is catalog metadata, and why something failed
//! is reduced to a fixed word there, because a message can quote the page.
//!
//! The page is made when an account's profile opens, so the first read does not wait for it, and
//! let go after a quiet spell. It never plays.

use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

use goosic_protocol::CatalogPage;
use goosic_shell_support::membership::{self, Membership};
use goosic_shell_support::{bridge, login};
use goosic_web_host::protocol::{Change, Code, Event, OwnPlaylist, Reader as Source, Surface};
use tao::event_loop::EventLoopProxy;
use tao::window::Window;
use uuid::Uuid;

use crate::{drawing, profile::Profile, report, UserEvent};

const PROGRAM: &str =
    include_str!("../../../goosic-swift/Sources/GoosicSwift/Resources/PersonalCatalog.js");
/// The picture on the page's own account button, which it draws a moment after it loads. The
/// sign-in reads the same one.
const PICTURE: &str = r#"(async () => {
  const photo = (src) => /^https:\/\/(?:[a-z0-9-]+\.)*(?:googleusercontent\.com|ggpht\.com)\//i.test(src);
  for (let tries = 0; tries < 40; tries += 1) {
    const images = document.querySelectorAll('ytmusic-settings-button img, #avatar-btn img');
    const found = Array.from(images, (image) => image.src).find(photo);
    if (found) return found;
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  return '';
})()"#;
/// How long a request may wait, the page's own load included.
const REQUEST: Duration = Duration::from_secs(45);
const IDLE: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(120);
/// The page has loaded and its own configuration has not.
const NOT_READY: Duration = Duration::from_secs(1);
const MAX_ANSWER: usize = 8 * 1024 * 1024;
const MAX_CURSORS: usize = 512;

pub enum Reply {
    Loaded(Uuid),
    Refused(Uuid),
    Answer(Uuid, String),
}

enum Asked {
    Page(Source),
    Change,
    Picture,
    Membership,
}

struct Job {
    request: NonZeroU64,
    call: String,
    asked: Asked,
    deadline: Instant,
    /// Where the page leaves the answer.
    slot: Uuid,
    started: bool,
    asking: bool,
    next: Instant,
}

struct Page {
    id: Uuid,
    view: wry::WebView,
    ready: bool,
    /// Whether it counts as seen; see `drawing`.
    seen: bool,
}

/// A page nobody asks anything of is hidden. One that is loading, or has a request to answer, is
/// not: it draws the account's picture late, and a hidden page's timers are slow.
fn is_seen(ready: bool, asked: bool) -> bool {
    !ready || asked
}

#[derive(Default)]
pub struct Reader {
    page: Option<Page>,
    jobs: VecDeque<Job>,
    /// The upstream continuation behind each handle the shell was given.
    cursors: HashMap<NonZeroU64, (Source, String)>,
    issued: u64,
    idle_since: Option<Instant>,
}

fn failed(request_id: NonZeroU64, code: Code) {
    report(&Event::Error {
        code,
        request_id: Some(request_id),
    });
}

impl Reader {
    pub fn read(&mut self, request: NonZeroU64, source: Source, cursor: Option<NonZeroU64>) {
        let continuation = match cursor {
            None => None,
            // A handle answers for the reader it was given to and no other.
            Some(handle) => match self.cursors.get(&handle) {
                Some((issued, continuation)) if *issued == source => Some(continuation.clone()),
                _ => return failed(request, Code::InvalidCommand),
            },
        };
        let call = match &source {
            Source::Browse { browse_id, shape } => {
                call("browse", &(browse_id, "", continuation, shape, true))
            }
            Source::Radio { video_id } => call("radio", &(video_id, continuation)),
        };
        self.push(request, call, Asked::Page(source));
    }

    pub fn change(&mut self, request: NonZeroU64, change: &Change) {
        let Ok(mut arguments) = serde_json::to_value(change) else {
            return failed(request, Code::InvalidCommand);
        };
        let operation = arguments
            .as_object_mut()
            .and_then(|fields| fields.remove("operation"));
        self.push(
            request,
            call("mutate", &(operation, arguments)),
            Asked::Change,
        );
    }

    pub fn picture(&mut self, request: NonZeroU64) {
        self.push(request, PICTURE.into(), Asked::Picture);
    }

    pub fn membership(&mut self, request: NonZeroU64) {
        self.push(request, call("membership", &[(); 0]), Asked::Membership);
    }

    fn push(&mut self, request: NonZeroU64, call: String, asked: Asked) {
        let now = Instant::now();
        self.jobs.push_back(Job {
            request,
            call,
            asked,
            deadline: now + REQUEST,
            slot: Uuid::new_v4(),
            started: false,
            asking: false,
            next: now,
        });
    }

    /// Makes the page if there is none.
    pub fn warm(
        &mut self,
        profile: &mut Profile,
        window: &Window,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        if self.page.is_some() {
            return;
        }
        let id = Uuid::new_v4();
        match open(id, profile, window, proxy) {
            Some(view) => {
                self.page = Some(Page {
                    id,
                    view,
                    ready: false,
                    seen: true,
                });
                self.idle_since = Some(Instant::now());
            }
            None => self.fail_all(Code::Unavailable),
        }
    }

    fn fail_all(&mut self, code: Code) {
        for job in self.jobs.drain(..) {
            failed(job.request, code);
        }
    }

    /// Everything goes when the profile does: the page, what was asked, and its cursors.
    pub fn close(&mut self) {
        self.fail_all(Code::NoProfile);
        *self = Self {
            issued: self.issued,
            ..Self::default()
        };
    }

    pub fn wake(&self) -> Option<Instant> {
        let ready = self.page.as_ref().is_some_and(|page| page.ready);
        let jobs = self.jobs.iter().map(|job| {
            if ready && !job.asking {
                job.next.min(job.deadline)
            } else {
                job.deadline
            }
        });
        let idle = self
            .idle_since
            .filter(|_| self.page.is_some() && self.jobs.is_empty())
            .map(|since| since + IDLE);
        jobs.chain(idle).min()
    }

    pub fn tick(
        &mut self,
        profile: Option<&mut Profile>,
        window: &Window,
        proxy: &EventLoopProxy<UserEvent>,
    ) {
        let now = Instant::now();
        self.jobs.retain(|job| {
            let waiting = now < job.deadline;
            if !waiting {
                failed(job.request, Code::Timeout);
            }
            waiting
        });
        if let Some(page) = self.page.as_mut().filter(|_| cfg!(windows)) {
            let seen = is_seen(page.ready, !self.jobs.is_empty());
            let changed = std::mem::replace(&mut page.seen, seen) != seen;
            drawing::tell(&page.view, changed.then_some(seen));
        }
        if self.jobs.is_empty() {
            if self.idle_since.is_some_and(|since| now >= since + IDLE) {
                self.page = None;
                self.idle_since = None;
            }
            return;
        }
        self.idle_since = Some(now);
        if let Some(profile) = profile {
            self.warm(profile, window, proxy);
        }
        let Some(page) = self.page.as_ref().filter(|page| page.ready) else {
            return;
        };
        for job in &mut self.jobs {
            if job.asking || now < job.next {
                continue;
            }
            if !job.started {
                job.started = page
                    .view
                    .evaluate_script(&start_script(job.slot, &job.call))
                    .is_ok();
                job.next = now + POLL;
                continue;
            }
            job.asking = true;
            let (slot, sender) = (job.slot, proxy.clone());
            let asked = page
                .view
                .evaluate_script_with_callback(&poll_script(slot), move |raw| {
                    let _ = sender.send_event(UserEvent::Personal(Reply::Answer(slot, raw)));
                });
            if asked.is_err() {
                job.asking = false;
                job.next = now + NOT_READY;
            }
        }
    }

    pub fn receive(&mut self, reply: Reply) {
        match reply {
            Reply::Loaded(id) => {
                if let Some(page) = self.page.as_mut().filter(|page| page.id == id) {
                    page.ready = true;
                    // A document replaces the last one with everything it was working on.
                    for job in &mut self.jobs {
                        (job.started, job.asking) = (false, false);
                        job.next = Instant::now();
                    }
                }
            }
            Reply::Refused(id) => {
                if self.page.as_ref().is_some_and(|page| page.id == id) {
                    self.page = None;
                    report(&Event::NavigationRefused {
                        surface: Surface::Personal,
                    });
                    self.fail_all(Code::Unavailable);
                }
            }
            Reply::Answer(slot, raw) => {
                let Some(at) = self.jobs.iter().position(|job| job.slot == slot) else {
                    return;
                };
                let answer = Some(raw)
                    .filter(|raw| raw.len() <= MAX_ANSWER)
                    .and_then(|raw| serde_json::from_str::<String>(&raw).ok())
                    .unwrap_or_default();
                let job = &mut self.jobs[at];
                job.asking = false;
                let (verdict, body) = match answer.split_once(':') {
                    Some(parts) => parts,
                    None => {
                        job.next = Instant::now() + POLL;
                        return;
                    }
                };
                if verdict == "notReady" {
                    job.started = false;
                    job.next = Instant::now() + NOT_READY;
                    return;
                }
                let Some(job) = self.jobs.remove(at) else {
                    return;
                };
                match (verdict, job.asked) {
                    ("ok", Asked::Page(source)) => self.answer_page(job.request, source, body),
                    ("ok", Asked::Change) => answer_change(job.request, body),
                    ("ok", Asked::Picture) => report(&Event::Picture {
                        request_id: job.request,
                        avatar_url: login::account_picture(Some(body)),
                    }),
                    ("ok", Asked::Membership) => report(&Event::Membership {
                        request_id: job.request,
                        premium: premium(body),
                    }),
                    ("signedOut", _) => failed(job.request, Code::SignedOut),
                    _ => failed(job.request, Code::Unavailable),
                }
            }
        }
    }

    fn answer_page(&mut self, request_id: NonZeroU64, source: Source, body: &str) {
        let Some((mut page, entries)) = decode_page(body) else {
            return failed(request_id, Code::Unavailable);
        };
        let cursor = page
            .next_cursor
            .take()
            .filter(|continuation| !continuation.is_empty())
            .and_then(|continuation| {
                // The oldest goes, which is the least likely to be on screen still.
                if self.cursors.len() >= MAX_CURSORS {
                    if let Some(oldest) = self.cursors.keys().min().copied() {
                        self.cursors.remove(&oldest);
                    }
                }
                self.issued += 1;
                let handle = NonZeroU64::new(self.issued)?;
                self.cursors.insert(handle, (source, continuation));
                Some(handle)
            });
        report(&Event::Page {
            request_id,
            page: Box::new(page),
            entries,
            cursor,
        });
    }
}

/// Whether the account has Premium, by the shared rule.
fn premium(body: &str) -> Option<bool> {
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Said {
        subscriber: Option<bool>,
        upsell: Option<bool>,
    }
    let said: Said = serde_json::from_str(body).unwrap_or_default();
    membership::membership(said.subscriber, said.upsell).map(|has| has == Membership::Premium)
}

/// The page, and beside each of its tracks the playlist entry it is.
fn decode_page(body: &str) -> Option<(CatalogPage, Vec<Option<String>>)> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let entries: Vec<Option<String>> = value["tracks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|track| track["entryId"].as_str().map(str::to_owned))
        .collect();
    let page = serde_json::from_value(value).ok()?;
    let named = entries.iter().any(Option::is_some);
    Some((page, if named { entries } else { Vec::new() }))
}

fn answer_change(request_id: NonZeroU64, body: &str) {
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "camelCase", default)]
    struct Answer {
        playlist_id: Option<String>,
        value: Option<Vec<OwnPlaylist>>,
    }
    // Most changes answer with what InnerTube said, which is nobody's business here.
    let answer: Answer = serde_json::from_str(body).unwrap_or_default();
    report(&Event::Changed {
        request_id,
        playlist_id: answer.playlist_id,
        playlists: answer.value.unwrap_or_default(),
    });
}

/// Arguments cross as one JSON literal, spread into the call, so no value is ever spliced into the
/// program as source.
fn call(function: &str, arguments: &impl serde::Serialize) -> String {
    let arguments = serde_json::to_string(arguments).unwrap_or_else(|_| "[]".into());
    format!("GoosicPersonalCatalog.{function}(...{arguments})")
}

fn start_script(slot: Uuid, call: &str) -> String {
    format!(
        r#"(() => {{
        if (window !== window.top || location.origin !== 'https://{host}') return;
        const slots = (window.goosicPersonal ??= {{}});
        slots['{slot}'] = '';
        (async () => {{
        {PROGRAM}
        return await {call};
        }})().then(
          value => {{ slots['{slot}'] = 'ok:' + value; }},
          error => {{
            const text = String(error?.message ?? '');
            slots['{slot}'] = text.includes('GOOSIC_SIGNED_OUT') ? 'signedOut:'
              : text.includes('session context is unavailable') ? 'notReady:' : 'failed:';
          }});
        }})()"#,
        host = bridge::ALLOWED_HOST,
    )
}

fn poll_script(slot: Uuid) -> String {
    format!(
        r#"(() => {{
        const slots = window.goosicPersonal, value = slots?.['{slot}'];
        if (value) delete slots['{slot}'];
        return value || '';
        }})()"#
    )
}

fn open(
    id: Uuid,
    profile: &mut Profile,
    window: &Window,
    proxy: &EventLoopProxy<UserEvent>,
) -> Option<wry::WebView> {
    let (loaded, refusals) = (proxy.clone(), proxy.clone());
    let refused = move || {
        let _ = refusals.send_event(UserEvent::Personal(Reply::Refused(id)));
    };
    let builder = crate::with_user_agent(profile.builder()).with_autoplay(false);
    // One handler for both: WKWebView shows a foreign main document only once it commits.
    #[cfg(target_os = "macos")]
    let builder = builder.with_on_page_load_handler(move |event, url| {
        if !bridge::allows_player_document(&url) {
            refused();
        } else if matches!(event, wry::PageLoadEvent::Finished) && url != "about:blank" {
            let _ = loaded.send_event(UserEvent::Personal(Reply::Loaded(id)));
        }
    });
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_on_page_load_handler(move |event, url| {
        if matches!(event, wry::PageLoadEvent::Finished) && url != "about:blank" {
            let _ = loaded.send_event(UserEvent::Personal(Reply::Loaded(id)));
        }
    });
    #[cfg(windows)]
    let builder = crate::navigation::protect(builder, refused);
    let url = format!("https://{}/", bridge::ALLOWED_HOST);
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let view = builder.build_gtk(window.default_vbox()?).ok()?;
        profile.settle(&view);
        crate::navigation::protect(&view, bridge::allows_player_document, refused);
        view.load_url(&url).ok()?;
        Some(view)
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    builder.with_url(url).build(window).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_web_host::protocol::{Rating, Shape};

    #[test]
    fn gpui_uses_its_artwork_aware_personal_browse() {
        let mut reader = Reader::default();
        reader.read(
            NonZeroU64::MIN,
            Source::Browse {
                browse_id: "MPREalbum".into(),
                shape: Shape::Tracks,
            },
            None,
        );
        assert_eq!(
            reader.jobs[0].call,
            r#"GoosicPersonalCatalog.browse(...["MPREalbum","",null,"tracks",true])"#
        );
    }

    #[test]
    fn a_page_keeps_its_entries_beside_its_songs() {
        let body = r#"{"id":"personal:VLPL1","title":"Mine","subtitle":"","shelves":[],
            "tracks":[{"kind":"song","id":"abcdefghijk","title":"A","subtitle":"","artist":null,
            "duration":null,"thumbnail":null,"videoId":"abcdefghijk","explicit":false,
            "entryId":"E1"}],"thumbnail":null,"nextCursor":"private","truncated":false}"#;
        let (page, entries) = decode_page(body).unwrap();
        assert_eq!(page.tracks.len(), 1);
        assert_eq!(entries, [Some("E1".into())]);
        assert_eq!(page.next_cursor.as_deref(), Some("private"));
        assert!(decode_page("{}").is_none());
    }

    #[test]
    fn the_page_is_hidden_only_while_it_has_nothing_to_do() {
        assert!(is_seen(false, false), "still loading");
        assert!(is_seen(false, true));
        assert!(is_seen(true, true));
        assert!(!is_seen(true, false));
    }

    #[test]
    fn nothing_the_shell_sends_becomes_source() {
        let mut reader = Reader::default();
        let request = NonZeroU64::MIN;
        reader.change(
            request,
            &Change::RenamePlaylist {
                playlist_id: "PL1".into(),
                title: "\"); alert(1); (\"".into(),
            },
        );
        // The title stays inside its quotes. The keys come in whichever order this build has.
        let call = &reader.jobs[0].call;
        let sent = call
            .strip_prefix("GoosicPersonalCatalog.mutate(...")
            .and_then(|call| call.strip_suffix(")"))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(sent).unwrap(),
            serde_json::json!([
                "renamePlaylist",
                {"playlistId": "PL1", "title": "\"); alert(1); (\""}
            ])
        );
        reader.change(
            request,
            &Change::RateTrack {
                video_id: "abcdefghijk".into(),
                status: Rating::Like,
            },
        );
        assert!(reader.jobs[1].call.contains(r#""status":"LIKE""#));
    }

    #[test]
    fn a_full_map_lets_only_its_oldest_cursor_go() {
        let mut reader = Reader::default();
        let source = Source::Radio {
            video_id: "abcdefghijk".into(),
        };
        let body = r#"{"id":"p","title":"","subtitle":"","shelves":[],"tracks":[],
            "thumbnail":null,"nextCursor":"next","truncated":false}"#;
        assert!(decode_page(body).is_some());
        for _ in 0..=MAX_CURSORS {
            reader.answer_page(NonZeroU64::MIN, source.clone(), body);
        }
        assert_eq!(reader.cursors.len(), MAX_CURSORS);
        assert!(!reader.cursors.contains_key(&NonZeroU64::MIN));
        assert!(reader.cursors.contains_key(&NonZeroU64::new(2).unwrap()));
    }

    #[test]
    fn a_cursor_answers_only_for_the_reader_it_was_given_to() {
        let mut reader = Reader::default();
        let home = Source::Browse {
            browse_id: "FEmusic_home".into(),
            shape: Shape::Shelves,
        };
        let handle = NonZeroU64::new(7).unwrap();
        reader.cursors.insert(handle, (home.clone(), "next".into()));
        let other = Source::Radio {
            video_id: "abcdefghijk".into(),
        };
        reader.read(NonZeroU64::MIN, other, Some(handle));
        assert!(reader.jobs.is_empty());
        reader.read(NonZeroU64::MIN, home, Some(handle));
        assert!(reader.jobs[0].call.contains(r#""next","shelves""#));
        reader.close();
        assert!(reader.cursors.is_empty());
    }
}

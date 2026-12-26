//! Catalog artwork over HTTPS, for GPUI's `img(uri)`.
//!
//! GPUI fetches `ImageSource::Uri` through the application's `HttpClient`, and the default is a
//! client that refuses everything. This installs one that holds the same line as the other
//! shells' artwork loaders: catalog artwork is public CDN content, so it is fetched anonymously
//! (AGENTS.md section 3). The agent has no cookie jar (ureq's `cookies` feature is off, so there
//! is nothing to share), the request carries only the headers `request_headers` lists, and a URL
//! is refused before any connection unless it is https on a host the shared rule
//! `goosic_shell_support::artwork` allows. Redirects are followed by hand so each hop is checked
//! against the same rule; the library is never allowed to follow one to somewhere else.
//!
//! Nothing here logs a URL: a failure logs a fixed code, because a URL can carry an identifier.

use std::collections::VecDeque;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Result};
use futures::future::BoxFuture;
use http_client::{http, AsyncBody, HttpClient, Response, Url};
use ureq::config::Config;

use goosic_shell_support::artwork::{is_allowed_parsed, MAX_BYTES, MAX_CONCURRENT_FETCHES};

const TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "Goosic";
const MAX_REDIRECTS: u32 = 3;

/// Edge sizes (pixels) the image host is asked for. A request is rounded up to the next one so
/// the same picture is shared by neighbouring layouts and never drawn blurry. 320 is a card on a
/// display of twice the density, which is most of what a page holds.
const BUCKETS: [u32; 8] = [120, 226, 288, 320, 544, 720, 1080, 1440];

/// The visual identity may outlive a single render, but never a change of account.
pub fn visual_scope(state: &goosic_gpui::state::ShellState) -> crate::artwork_attempt::Scope {
    crate::artwork_attempt::Scope::new(
        state
            .account()
            .map(|account| account.webkit_profile_id.as_str()),
        state.account_busy()
            || state.session_expired
            || (state.signed_in()
                && (!state.account_metadata_available()
                    || state.accounts_refreshing()
                    || !state.host_is_ready())),
    )
}

#[cfg(test)]
pub fn synthetic_artwork_client() -> (
    Arc<dyn HttpClient>,
    Arc<std::sync::atomic::AtomicUsize>,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    use http_client::{AsyncBody, FakeHttpClient, Response};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = Arc::new(AtomicUsize::new(0));
    let mode = Arc::new(AtomicUsize::new(0));
    let client = FakeHttpClient::create({
        let calls = calls.clone();
        let mode = mode.clone();
        move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            let mode = mode.load(Ordering::SeqCst);
            async move {
                let (status, body): (u16, Vec<u8>) = match mode {
                    0 => (404, Vec::new()),
                    1 => {
                        let mut png = std::io::Cursor::new(Vec::new());
                        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                            64,
                            64,
                            image::Rgba([40, 80, 150, 255]),
                        ))
                        .write_to(&mut png, image::ImageFormat::Png)
                        .unwrap();
                        (200, png.into_inner())
                    }
                    _ => (200, b"not an image".to_vec()),
                };
                Ok(Response::builder()
                    .status(status)
                    .body(AsyncBody::from(body))?)
            }
        }
    });
    (client, calls, mode)
}

/// Whether `raw` may be requested at all: https, no credentials in the URL, the default port,
/// and a host the shared artwork rule allows (matched on a label boundary).
pub fn is_fetchable(raw: &str) -> bool {
    fetchable_url(raw).is_some()
}

fn fetchable_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    let allowed = url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && is_allowed_parsed(&url);
    allowed.then_some(url)
}

/// The pixel edge to ask for: logical size times the display scale, rounded up.
pub fn pixels_for(logical: f32, scale_factor: f32) -> u32 {
    let wanted = (logical * scale_factor).ceil();
    if wanted.is_finite() && wanted > 0.0 {
        wanted as u32
    } else {
        BUCKETS[0]
    }
}

/// Presentation: which size bucket to request. The longest explicit side is set
/// to the bucket that holds the requested pixel extent. Square art stays square;
/// a rectangular source keeps its supplied proportion. Crop and format options
/// are kept. A URL with no size token (a YouTube video frame, say) is unchanged.
pub fn sized_artwork_url(url: &str, pixels: u32) -> Option<String> {
    if !is_fetchable(url) {
        return None;
    }
    Some(with_size(url, bucket(pixels)))
}

fn bucket(pixels: u32) -> u32 {
    BUCKETS
        .iter()
        .copied()
        .find(|bucket| *bucket >= pixels)
        .unwrap_or(BUCKETS[BUCKETS.len() - 1])
}

/// The same picture asked for as a square as high as it is, and no higher than 1080. Its `p` has
/// the host choose what to keep; one without it, or without a size, is left as it is.
pub fn squared(url: &str) -> String {
    let crops = |url: &str| {
        let options = url.rsplit_once('=').map_or("", |(_, options)| options);
        options.split('-').any(|option| option == "p")
    };
    match explicit_dimensions(url) {
        Some((width, height)) if width != height && crops(url) => {
            let edge = height.min(1080);
            url.replace(
                &format!("=w{width}-h{height}"),
                &format!("=w{edge}-h{edge}"),
            )
        }
        _ => url.to_owned(),
    }
}

/// Only a positive, explicit w<n>-h<n> pair is evidence of a rectangular source.
/// An unknown or malformed size must never create an invented aspect ratio.
fn explicit_dimensions(url: &str) -> Option<(u64, u64)> {
    let (_, options) = url.rsplit_once('=')?;
    let mut tokens = options.split('-');
    let width = tokens.next()?.strip_prefix('w')?;
    let height = tokens.next()?.strip_prefix('h')?;
    let positive = |value: &str| {
        if value.is_empty() || !value.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        value.parse::<u64>().ok().filter(|n| *n > 0)
    };
    Some((positive(width)?, positive(height)?))
}

/// Round the sides to pixels without exceeding the chosen longest-side bucket.
/// Use a wide intermediate so even hostile numeric hints cannot overflow.
fn bucket_dimensions((width, height): (u64, u64), edge: u32) -> (u32, u32) {
    let longest = u128::from(width.max(height).max(1));
    let scale = |side: u64| {
        ((u128::from(side) * u128::from(edge) + longest / 2) / longest)
            .clamp(1, u128::from(edge.max(1))) as u32
    };
    (scale(width), scale(height))
}

/// Album artwork keeps its normal square fill. A track explicitly marked as video,
/// a source with rectangular size tokens, or a known YouTube video-frame URL remains
/// whole. Playlist/watch rows may label a video as Song; this is only a display hint,
/// never a change to its kind, metadata, or official artwork source.
pub fn track_picture(raw: &str, pixels: u32, video: bool) -> Option<(String, bool)> {
    let parsed = fetchable_url(raw)?;
    let whole = video
        || explicit_dimensions(raw).is_some_and(|(w, h)| w != h)
        || parsed
            .host_str()
            .is_some_and(|host| video_frame_path(host, parsed.path()));
    // Rewriting and cache keys use the caller's original spelling, not a normalized URL.
    Some((with_size(raw, bucket(pixels)), whole))
}

fn video_frame_path(host: &str, path: &str) -> bool {
    (host == "ytimg.com" || host.ends_with(".ytimg.com"))
        && (path.starts_with("/vi/") || path.starts_with("/vi_webp/"))
}

fn with_size(url: &str, edge: u32) -> String {
    let Some((base, options)) = url.rsplit_once('=') else {
        return url.to_owned();
    };
    let (token, rest) = options.split_once('-').unwrap_or((options, ""));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let join = |size: String, rest: &str| {
        if rest.is_empty() {
            format!("{base}={size}")
        } else {
            format!("{base}={size}-{rest}")
        }
    };
    if token.strip_prefix('s').is_some_and(digits) {
        join(format!("s{edge}"), rest)
    } else if token.strip_prefix('w').is_some_and(digits) {
        let rest = match rest.split_once('-') {
            Some((height, after)) if height.strip_prefix('h').is_some_and(digits) => after,
            None if rest.strip_prefix('h').is_some_and(digits) => "",
            _ => rest,
        };
        let (width, height) = explicit_dimensions(url)
            .map(|ratio| bucket_dimensions(ratio, edge))
            .unwrap_or((edge, edge));
        join(format!("w{width}-h{height}"), rest)
    } else {
        url.to_owned()
    }
}

/// Every header an artwork request carries. Nothing is copied from the request GPUI hands in, so
/// no cookie, `Authorization` or account header can reach the wire.
pub fn request_headers() -> [(&'static str, &'static str); 2] {
    [("User-Agent", USER_AGENT), ("Accept", "image/*")]
}

/// The files last fetched, so a cover scrolled back to is not fetched again. They are in memory
/// only, and a few hundred covers fit.
#[derive(Default)]
struct Recent {
    files: VecDeque<(String, Vec<u8>)>,
    bytes: usize,
}

const RECENT_BYTES: usize = 8 * 1024 * 1024;

impl Recent {
    fn take(&mut self, url: &str) -> Option<Vec<u8>> {
        let at = self.files.iter().position(|(held, _)| held == url)?;
        let file = self.files.remove(at)?;
        let bytes = file.1.clone();
        self.files.push_back(file);
        Some(bytes)
    }

    fn keep(&mut self, url: String, file: &[u8], most: usize) {
        if file.len() > most / 8 || self.files.iter().any(|(held, _)| *held == url) {
            return;
        }
        self.bytes += file.len();
        self.files.push_back((url, file.to_vec()));
        while self.bytes > most {
            let Some((_, old)) = self.files.pop_front() else {
                break;
            };
            self.bytes -= old.len();
        }
    }
}

type Answer = futures::channel::oneshot::Sender<Result<(u16, Vec<u8>)>>;

/// A fixed set of workers, so a dense page costs neither hundreds of connections nor hundreds of
/// threads. They end when the client, which holds the only sender, is dropped.
fn spawn_workers(agent: &ureq::Agent) -> mpsc::Sender<(String, Answer)> {
    let (jobs, queue) = mpsc::channel::<(String, Answer)>();
    let queue = Arc::new(Mutex::new(queue));
    for _ in 0..MAX_CONCURRENT_FETCHES {
        let agent = agent.clone();
        let queue = queue.clone();
        // A machine that cannot start a thread has fewer workers; with none, `send` refuses.
        let _ = std::thread::Builder::new()
            .name("goosic-artwork".into())
            .spawn(move || loop {
                let job = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok((target, answer)) = job else { return };
                // The picture may have scrolled away while it waited.
                if !answer.is_canceled() {
                    let _ = answer.send(fetch(&agent, target));
                }
            });
    }
    jobs
}

/// The `HttpClient` GPUI fetches artwork through.
pub struct AnonymousImageClient {
    user_agent: http::HeaderValue,
    jobs: mpsc::Sender<(String, Answer)>,
    recent: Arc<Mutex<Recent>>,
}

impl AnonymousImageClient {
    pub fn new() -> Self {
        let config = Config::builder()
            .https_only(true)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .user_agent(USER_AGENT)
            .build();
        Self {
            user_agent: http::HeaderValue::from_static(USER_AGENT),
            jobs: spawn_workers(&config.new_agent()),
            recent: Default::default(),
        }
    }
}

impl Default for AnonymousImageClient {
    fn default() -> Self {
        Self::new()
    }
}

fn fetch(agent: &ureq::Agent, first: String) -> Result<(u16, Vec<u8>)> {
    let mut target = first;
    for _ in 0..=MAX_REDIRECTS {
        let parsed = fetchable_url(&target).ok_or_else(|| anyhow!("artwork: refused host"))?;
        let mut request = agent.get(&target);
        for (name, value) in request_headers() {
            request = request.header(name, value);
        }
        let mut response = request
            .call()
            .map_err(|_| anyhow!("artwork: fetch failed"))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            let next = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| parsed.join(value).ok())
                .ok_or_else(|| anyhow!("artwork: fetch failed"))?;
            target = next.to_string();
            continue;
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_BYTES as u64)
            .read_to_vec()
            .map_err(|_| anyhow!("artwork: fetch failed"))?;
        return Ok((status, bytes));
    }
    Err(anyhow!("artwork: fetch failed"))
}

impl HttpClient for AnonymousImageClient {
    fn user_agent(&self) -> Option<&http::HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        req: http::Request<AsyncBody>,
    ) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
        let target = req.uri().to_string();
        if req.method() != http::Method::GET || !is_fetchable(&target) {
            log::warn!("artwork: refused host");
            return Box::pin(async { Err(anyhow!("artwork: refused host")) });
        }
        let recent = self.recent.clone();
        let held = recent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(&target);
        if let Some(bytes) = held {
            return Box::pin(async { Ok(Response::new(AsyncBody::from(bytes))) });
        }
        let (sender, receiver) = futures::channel::oneshot::channel();
        let queued = self.jobs.send((target.clone(), sender));
        Box::pin(async move {
            queued.map_err(|_| anyhow!("artwork: fetch failed"))?;
            let (status, bytes) = receiver
                .await
                .map_err(|_| anyhow!("artwork: fetch failed"))?
                .inspect_err(|error| log::warn!("{error}"))?;
            if status == 200 {
                recent
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .keep(target, &bytes, RECENT_BYTES);
            }
            Ok(http::Response::builder()
                .status(status)
                .body(AsyncBody::from(bytes))?)
        })
    }
}

/// Installs the anonymous client as GPUI's HTTP client.
pub fn install(cx: &mut gpui::App) {
    cx.set_http_client(Arc::new(AnonymousImageClient::new()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keep_track_picture_whole(raw: &str, video: bool) -> bool {
        track_picture(raw, 320, video).is_some_and(|(_, whole)| whole)
    }

    // Independent pre-optimization decision model. No HTTP requests are made.
    fn reference(raw: &str, pixels: u32, video: bool) -> Option<(String, bool)> {
        let parsed = Url::parse(raw).ok()?;
        let host = parsed.host_str()?.to_ascii_lowercase();
        let allowed = goosic_shell_support::artwork::ALLOWED_HOST_SUFFIXES
            .iter()
            .any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")));
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
            || !allowed
        {
            return None;
        }
        let edge = BUCKETS
            .iter()
            .copied()
            .find(|size| *size >= pixels)
            .unwrap_or(1440);
        Some((
            with_size(raw, edge),
            video
                || explicit_dimensions(raw).is_some_and(|(w, h)| w != h)
                || video_frame_path(&host, parsed.path()),
        ))
    }

    #[test]
    fn parsed_artwork_keeps_identical_request_fit_and_redirect_decisions() {
        for scheme in ["http", "https", "HTTPS", "ftp"] {
            for authority in [
                "i.ytimg.com",
                "YTIMG.COM",
                "lh3.googleusercontent.com",
                "gstatic.com",
                "img.youtube.com",
                "ggpht.com",
                "ytimg.com.",
                "xytimg.com",
                "ytimg.com.invalid",
                "localhost",
                "xn--exmple-cua.invalid",
                "",
            ] {
                for credentials in ["", "name@", "name:word@"] {
                    for port in ["", ":443", ":447"] {
                        for tail in [
                            "/a",
                            "/vi/synthetic/frame",
                            "/vi_webp/synthetic/frame",
                            "/art=w720-h480-p",
                            "/art=w12-h0",
                            "/art=s120-p?x=%2F",
                            "/a#fragment",
                        ] {
                            let raw = format!("{scheme}://{credentials}{authority}{port}{tail}");
                            for px in [0, 120, 121, 301, 720, u32::MAX] {
                                for video in [true, false] {
                                    let expected = reference(&raw, px, video);
                                    assert_eq!(track_picture(&raw, px, video), expected);
                                    assert_eq!(
                                        sized_artwork_url(&raw, px),
                                        expected.map(|(s, _)| s)
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        for raw in [
            "https://i.ytimg.com/vi/synthetic/a?x=1",
            "HTTPS://GGPhT.com/a/b",
            "https://gstatic.com:443/hi",
            "https://lh3.googleusercontent.com/t",
        ] {
            let parsed = fetchable_url(raw).unwrap();
            for dest in [
                "next",
                "./other",
                "../parent",
                "?x=2",
                "#frag",
                "/new",
                "//localhost/t",
                "https://static.gstatic.com/img",
                "http://ytimg.com/a",
                "https://img.ytimg.com:91/a",
                "https://account@ggpht.com/img",
                "http://[",
            ] {
                let pre = Url::parse(raw).unwrap().join(dest).ok();
                let new = parsed.join(dest).ok();
                assert_eq!(pre, new);
                if let Some(next) = new {
                    assert_eq!(
                        is_fetchable(next.as_str()),
                        reference(next.as_str(), 320, false).is_some()
                    );
                }
            }
        }
    }

    #[test]
    fn only_a_picture_the_host_crops_is_asked_for_as_a_square() {
        let base = "https://lh3.googleusercontent.com/a";
        for (options, square) in [
            ("=w2880-h1200-p-l90-rj", "=w1080-h1080-p-l90-rj"),
            ("=w1440-h600-p-l90-rj", "=w600-h600-p-l90-rj"),
            ("=w2880-h1200-l90-rj", "=w2880-h1200-l90-rj"),
            ("=w544-h544-p-l90-rj", "=w544-h544-p-l90-rj"),
            ("=s1080-p", "=s1080-p"),
            ("", ""),
        ] {
            assert_eq!(
                squared(&format!("{base}{options}")),
                format!("{base}{square}")
            );
        }
    }

    #[test]
    fn the_shared_rule_decides_the_host_and_this_adds_url_shape() {
        assert!(is_fetchable(
            "https://lh3.googleusercontent.com/a=w544-h544"
        ));
        assert!(is_fetchable(
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"
        ));
        assert!(!is_fetchable(
            "https://lh3.googleusercontent.com.evil.test/a"
        ));
        // What the shared rule does not look at: credentials and ports.
        assert!(!is_fetchable("https://user@lh3.googleusercontent.com/a"));
        assert!(!is_fetchable("https://lh3.googleusercontent.com:8443/a"));
        assert_eq!(sized_artwork_url("http://i.ytimg.com/a", 300), None);
    }

    #[test]
    fn sizes_are_rewritten_to_a_bucket_keeping_the_options() {
        let rewrite = |url, pixels| sized_artwork_url(url, pixels).unwrap();
        assert_eq!(
            rewrite("https://lh3.googleusercontent.com/a=w60-h60-l90-rj", 321),
            "https://lh3.googleusercontent.com/a=w544-h544-l90-rj"
        );
        // A card at twice the density is its own size, not the next one up.
        assert_eq!(
            rewrite("https://lh3.googleusercontent.com/a=w60-h60", 316),
            "https://lh3.googleusercontent.com/a=w320-h320"
        );
        assert_eq!(
            rewrite("https://lh3.googleusercontent.com/a=w226-h226", 226),
            "https://lh3.googleusercontent.com/a=w226-h226"
        );
        assert_eq!(
            rewrite("https://yt3.ggpht.com/a=s88-c-k", 100),
            "https://yt3.ggpht.com/a=s120-c-k"
        );
        assert_eq!(
            rewrite("https://lh3.googleusercontent.com/a=w60-h60", 99_999),
            "https://lh3.googleusercontent.com/a=w1440-h1440"
        );
        // No size token: unchanged rather than guessed at.
        assert_eq!(
            rewrite("https://i.ytimg.com/vi/x/hqdefault.jpg", 300),
            "https://i.ytimg.com/vi/x/hqdefault.jpg"
        );
        assert_eq!(
            rewrite("https://lh3.googleusercontent.com/a", 300),
            "https://lh3.googleusercontent.com/a"
        );
    }

    #[test]
    fn rectangular_dimensions_keep_their_ratio_and_square_keeps_its_bucket() {
        let base = "https://lh3.googleusercontent.com/synthetic";
        let rewrite = |options: &str, edge| with_size(&format!("{base}={options}"), edge);
        assert_eq!(
            rewrite("w640-h360-l90-rj", 544),
            format!("{base}=w544-h306-l90-rj")
        );
        assert_eq!(rewrite("w360-h640-p", 544), format!("{base}=w306-h544-p"));
        assert_eq!(rewrite("w400-h300", 320), format!("{base}=w320-h240"));
        assert_eq!(rewrite("w60-h60-l90", 226), format!("{base}=w226-h226-l90"));
        assert_eq!(rewrite("s60-c-k", 226), format!("{base}=s226-c-k"));
    }

    #[test]
    fn a_wide_fetch_uses_the_existing_longest_edge_bucket() {
        let base = "https://lh3.googleusercontent.com/synthetic";
        assert_eq!(
            sized_artwork_url(&format!("{base}=w640-h360"), 300),
            Some(format!("{base}=w320-h180"))
        );
    }

    #[test]
    fn invalid_or_extreme_dimensions_do_not_invent_an_aspect_or_overflow() {
        let base = "https://lh3.googleusercontent.com/synthetic";
        for invalid in ["w0-h360", "w640-h0", "w18446744073709551616-h360", "w640"] {
            let original = format!("{base}={invalid}");
            assert!(explicit_dimensions(&original).is_none());
            assert_eq!(with_size(&original, 226), format!("{base}=w226-h226"));
        }
        assert_eq!(bucket_dimensions((u64::MAX, 1), 1440), (1440, 1));
        assert_eq!(bucket_dimensions((1, u64::MAX), 1440), (1, 1440));
        assert_eq!(bucket_dimensions((u64::MAX, u64::MAX), 1440), (1440, 1440));
        // Unknown suffix remains untouched, not treated as a numeric height.
        assert_eq!(
            with_size(&format!("{base}=w640-hx-rj"), 226),
            format!("{base}=w226-h226-hx-rj")
        );
    }

    #[test]
    fn only_recognized_video_or_rectangular_track_sources_are_contained() {
        assert!(!keep_track_picture_whole(
            "https://lh3.googleusercontent.com/synthetic=w512-h512",
            false
        ));
        assert!(!keep_track_picture_whole(
            "https://lh3.googleusercontent.com/synthetic=s120-c",
            false
        ));
        assert!(!keep_track_picture_whole(
            "https://lh3.googleusercontent.com/synthetic=w0-h360",
            false
        ));
        assert!(keep_track_picture_whole(
            "https://lh3.googleusercontent.com/synthetic=w360-h640",
            false
        ));
        assert!(keep_track_picture_whole(
            "https://lh3.googleusercontent.com/synthetic=w512-h512",
            true
        ));
        // The playlist/watch parser can label this video frame as Song.
        assert!(keep_track_picture_whole(
            "https://i.ytimg.com/vi/synthetic/hqdefault.jpg",
            false
        ));
        assert!(keep_track_picture_whole(
            "https://i.ytimg.com/vi_webp/synthetic/hqdefault.webp",
            false
        ));
        assert!(!keep_track_picture_whole(
            "https://i.ytimg.com/other/synthetic.jpg",
            false
        ));
        assert!(!keep_track_picture_whole(
            "https://evilytimg.com/vi/synthetic/hqdefault.jpg",
            true
        ));
        assert!(!keep_track_picture_whole(
            "http://i.ytimg.com/vi/synthetic/hqdefault.jpg",
            true
        ));
    }

    #[test]
    fn video_frame_path_hint_checks_host_and_path_boundaries() {
        assert!(video_frame_path(
            "i.ytimg.com",
            "/vi/synthetic/hqdefault.jpg"
        ));
        assert!(video_frame_path(
            "i.ytimg.com",
            "/vi_webp/synthetic/img.webp"
        ));
        assert!(!video_frame_path(
            "evilytimg.com",
            "/vi/synthetic/hqdefault.jpg"
        ));
        assert!(!video_frame_path("i.ytimg.com", "/other/synthetic.jpg"));
    }

    #[test]
    fn pixels_follow_logical_size_and_scale() {
        assert_eq!(pixels_for(160.0, 2.0), 320);
        assert_eq!(pixels_for(150.0, 1.25), 188);
        assert_eq!(pixels_for(f32::NAN, 2.0), BUCKETS[0]);
    }

    #[test]
    fn the_files_last_used_are_kept_and_no_more_than_fit() {
        let mut recent = Recent::default();
        for name in ["a", "b", "c"] {
            recent.keep(name.into(), &[1; 10], 80);
        }
        assert_eq!(recent.take("a"), Some(vec![1; 10]));
        for name in ["d", "e", "f", "g", "h", "i"] {
            recent.keep(name.into(), &[1; 10], 80);
        }
        assert_eq!((recent.files.len(), recent.bytes), (8, 80));
        assert!(recent.take("b").is_none() && recent.take("a").is_some());
        recent.keep("large".into(), &[1; 11], 80);
        assert!(recent.take("large").is_none());
    }

    #[test]
    fn the_request_is_anonymous() {
        let headers = request_headers();
        for (name, _) in headers {
            let name = name.to_ascii_lowercase();
            assert!(
                !matches!(
                    name.as_str(),
                    "cookie" | "authorization" | "proxy-authorization"
                ) && !name.starts_with("x-goog")
                    && !name.starts_with("x-youtube"),
                "{name}"
            );
        }
        assert_eq!(headers.len(), 2);
    }

    #[test]
    fn a_refused_url_fails_without_a_request() {
        let client = AnonymousImageClient::new();
        let request = http::Request::builder()
            .uri("https://example.test/a.jpg")
            .body(AsyncBody::empty())
            .unwrap();
        let result = futures::executor::block_on(client.send(request));
        assert!(result.is_err());
    }

    /// Opt-in: `cargo test -p goosic-gpui -- --ignored artwork_live` (hits i.ytimg.com).
    #[test]
    #[ignore]
    fn artwork_live() {
        let client = AnonymousImageClient::new();
        let request = http::Request::builder()
            .uri("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
            .body(AsyncBody::empty())
            .unwrap();
        let response = futures::executor::block_on(client.send(request)).unwrap();
        assert_eq!(response.status(), 200);
    }
}

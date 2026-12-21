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

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Result};
use futures::future::BoxFuture;
use http_client::{http, AsyncBody, HttpClient, Response, Url};
use ureq::config::Config;

use goosic_shell_support::artwork::{is_allowed, MAX_BYTES, MAX_CONCURRENT_FETCHES};

const TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "Goosic";
const MAX_REDIRECTS: u32 = 3;

/// Edge sizes (pixels) the image host is asked for. A request is rounded up to the next one so
/// the same picture is shared by neighbouring layouts and never drawn blurry.
#[allow(dead_code)] // used by the screens that ask for sized covers
const BUCKETS: [u32; 7] = [120, 226, 288, 544, 720, 1080, 1440];

/// Whether `raw` may be requested at all: https, no credentials in the URL, the default port,
/// and a host the shared artwork rule allows (matched on a label boundary).
pub fn is_fetchable(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && is_allowed(raw)
}

/// The pixel edge to ask for: logical size times the display scale, rounded up.
#[allow(dead_code)] // the screens that draw covers call it
pub fn pixels_for(logical: f32, scale_factor: f32) -> u32 {
    let wanted = (logical * scale_factor).ceil();
    if wanted.is_finite() && wanted > 0.0 {
        wanted as u32
    } else {
        BUCKETS[0]
    }
}

/// Presentation: which size bucket to request. Candidate to move into `goosic-shell-support`.
///
/// `url` with its size token set to the bucket that holds `pixels` (square), or `None` when the
/// URL is not fetchable. The host serves any size named in the last segment, `=w226-h226-...` or
/// `=s226-...`; only that leading token changes, so crop and format options after it are kept.
/// A URL with neither token (a `i.ytimg.com` frame, say) is returned unchanged. This is the rule
/// `goosic-catalog` applies when it parses a response, kept in step with it.
#[allow(dead_code)] // the screens that draw covers call it
pub fn sized_artwork_url(url: &str, pixels: u32) -> Option<String> {
    if !is_fetchable(url) {
        return None;
    }
    let edge = BUCKETS
        .iter()
        .copied()
        .find(|bucket| *bucket >= pixels)
        .unwrap_or(BUCKETS[BUCKETS.len() - 1]);
    Some(with_size(url, edge))
}

#[allow(dead_code)] // the screens that draw covers call it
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
        join(format!("w{edge}-h{edge}"), rest)
    } else {
        url.to_owned()
    }
}

/// Every header an artwork request carries. Nothing is copied from the request GPUI hands in, so
/// no cookie, `Authorization` or account header can reach the wire.
pub fn request_headers() -> [(&'static str, &'static str); 2] {
    [("User-Agent", USER_AGENT), ("Accept", "image/*")]
}

/// A counting gate so a dense screen cannot open hundreds of connections at once.
struct Slots {
    free: Mutex<usize>,
    wake: Condvar,
}

impl Slots {
    fn take(&self) {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        while *free == 0 {
            free = self.wake.wait(free).unwrap_or_else(|e| e.into_inner());
        }
        *free -= 1;
    }

    fn give(&self) {
        *self.free.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.wake.notify_one();
    }
}

/// The `HttpClient` GPUI fetches artwork through.
pub struct AnonymousImageClient {
    agent: ureq::Agent,
    user_agent: http::HeaderValue,
    slots: Arc<Slots>,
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
            agent: config.new_agent(),
            user_agent: http::HeaderValue::from_static(USER_AGENT),
            slots: Arc::new(Slots {
                free: Mutex::new(MAX_CONCURRENT_FETCHES),
                wake: Condvar::new(),
            }),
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
        if !is_fetchable(&target) {
            return Err(anyhow!("artwork: refused host"));
        }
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
                .and_then(|value| Url::parse(&target).ok()?.join(value).ok())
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
        let (sender, receiver) = futures::channel::oneshot::channel();
        let agent = self.agent.clone();
        let slots = self.slots.clone();
        let spawned = std::thread::Builder::new()
            .name("goosic-artwork".into())
            .spawn(move || {
                slots.take();
                let result = fetch(&agent, target);
                slots.give();
                let _ = sender.send(result);
            });
        Box::pin(async move {
            spawned.map_err(|_| anyhow!("artwork: fetch failed"))?;
            let (status, bytes) = receiver
                .await
                .map_err(|_| anyhow!("artwork: fetch failed"))?
                .inspect_err(|error| log::warn!("{error}"))?;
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
            rewrite("https://lh3.googleusercontent.com/a=w60-h60-l90-rj", 300),
            "https://lh3.googleusercontent.com/a=w544-h544-l90-rj"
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
    fn pixels_follow_logical_size_and_scale() {
        assert_eq!(pixels_for(160.0, 2.0), 320);
        assert_eq!(pixels_for(150.0, 1.25), 188);
        assert_eq!(pixels_for(f32::NAN, 2.0), BUCKETS[0]);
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

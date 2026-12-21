//! One engine context per open C1 profile. A directory error must never select
//! the system's default store.
use uuid::Uuid;
use wry::{WebContext, WebViewBuilder};

pub struct Profile {
    pub id: Uuid,
    context: WebContext,
}

impl Profile {
    pub fn open(id: Uuid) -> Option<Self> {
        #[cfg(target_os = "macos")]
        let context = {
            // Older WKWebView silently falls back to the default store.
            if !objc2::available!(macos = 14.0) {
                return None;
            }
            WebContext::default()
        };
        #[cfg(not(target_os = "macos"))]
        let context = {
            #[cfg(windows)]
            if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
                return None;
            }
            let path = crate::storage::directory(&dirs::data_local_dir()?, id).ok()?;
            WebContext::new(Some(path))
        };
        Some(Self { id, context })
    }

    pub fn staged(stage: &crate::storage::Stage) -> Option<Self> {
        #[cfg(windows)]
        if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
            return None;
        }
        Some(Self {
            id: stage.id(),
            context: WebContext::new(Some(stage.path())),
        })
    }

    pub fn builder(&mut self) -> WebViewBuilder<'_> {
        // These pages are never seen. WebKit puts a page nobody sees to sleep a few seconds after it
        // is last heard, so a muted song would play on while its position stood still. The other
        // engines ignore this.
        let builder = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_background_throttling(wry::BackgroundThrottlingPolicy::Disabled)
            .with_download_started_handler(|_, _| false)
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny);
        #[cfg(target_os = "macos")]
        let builder = {
            use wry::WebViewBuilderExtDarwin;
            builder.with_data_store_identifier(*self.id.as_bytes())
        };
        builder
    }
}

/// Deletes everything the engine keeps for a closed profile, and says whether it did.
#[cfg(target_os = "macos")]
pub fn erase(id: Uuid, done: impl FnOnce(bool) + Send + 'static) {
    use wry::WebViewExtDarwin;
    if id == goosic_shell_support::bridge::GUEST_PROFILE_ID || !objc2::available!(macos = 14.0) {
        return done(false);
    }
    wry::WebView::remove_data_store(id.as_bytes(), move |result| done(result.is_ok()));
}

/// The engine's processes let go of their files a moment after the last view closes, so this tries
/// for a while. What is still left then is finished at the next start.
#[cfg(not(target_os = "macos"))]
pub fn erase(id: Uuid, done: impl FnOnce(bool) + Send + 'static) {
    std::thread::spawn(move || {
        let base = dirs::data_local_dir();
        let erased = base.is_some_and(|base| {
            (0..20).any(|attempt| {
                if attempt > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                crate::storage::erase(&base, id).is_ok()
            })
        });
        done(erased);
    });
}

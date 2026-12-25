//! One engine context per open C1 profile. A directory error must never select
//! the system's default store.
use uuid::Uuid;
use wry::{WebContext, WebViewBuilder};

pub struct Profile {
    pub id: Uuid,
    context: WebContext,
    /// The name of an account that is still in WinUI's own folder.
    #[cfg(windows)]
    named: Option<String>,
    /// The cookie file of an account that came from the GTK Flatpak.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    cookies: Option<std::path::PathBuf>,
}

/// Every page in one WebView2 folder has to be opened with the same arguments, or the second is
/// refused. These are `wry`'s own for a page that may play.
#[cfg(windows)]
const ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
                         --autoplay-policy=no-user-gesture-required";

impl Profile {
    #[cfg(target_os = "macos")]
    pub fn open(id: Uuid) -> Option<Self> {
        // Older WKWebView silently falls back to the default store.
        if !objc2::available!(macos = 14.0) {
            return None;
        }
        Some(Self {
            id,
            context: WebContext::default(),
        })
    }

    #[cfg(windows)]
    pub fn open(id: Uuid) -> Option<Self> {
        if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
            return None;
        }
        let base = dirs::data_local_dir()?;
        let theirs =
            crate::former::shared(&base, id).filter(|_| !crate::storage::exists(&base, id));
        let (path, named) = match theirs {
            Some(theirs) => (theirs.folder, Some(theirs.name)),
            None => (crate::storage::directory(&base, id).ok()?, None),
        };
        Some(Self {
            id,
            context: WebContext::new(Some(path)),
            named,
        })
    }

    #[cfg(target_os = "linux")]
    pub fn open(id: Uuid) -> Option<Self> {
        let base = dirs::data_local_dir()?;
        let path = if id == goosic_shell_support::bridge::GUEST_PROFILE_ID {
            crate::storage::directory(&base, id).ok()?
        } else {
            match crate::storage::directory_with_legacy(&base, id, &crate::former::gtk_folders()) {
                Ok(path) => path,
                Err(_) => {
                    // No empty substitute for a known account when its migration could not
                    // finish. Open reports Unavailable and the next attempt can retry.
                    eprintln!("goosic-web-host: the private profile could not be opened");
                    return None;
                }
            }
        };
        let cookies = path.join(crate::former::COOKIES);
        Some(Self {
            id,
            context: WebContext::new(Some(path)),
            cookies: cookies.is_file().then_some(cookies),
        })
    }

    #[cfg(target_os = "freebsd")]
    pub fn open(id: Uuid) -> Option<Self> {
        let base = dirs::data_local_dir()?;
        let new = !crate::storage::exists(&base, id);
        let path = crate::storage::directory(&base, id).ok()?;
        if new && id != goosic_shell_support::bridge::GUEST_PROFILE_ID {
            let folders = crate::former::gtk_folders();
            if crate::former::adopt(&folders, id, &path).is_err() {
                eprintln!("goosic-web-host: an earlier sign-in could not be carried over");
            }
        }
        let cookies = path.join(crate::former::COOKIES);
        Some(Self {
            id,
            context: WebContext::new(Some(path)),
            cookies: cookies.is_file().then_some(cookies),
        })
    }

    pub fn staged(stage: &crate::storage::Stage) -> Option<Self> {
        #[cfg(windows)]
        if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
            return None;
        }
        Some(Self {
            id: stage.id(),
            context: WebContext::new(Some(stage.path())),
            #[cfg(windows)]
            named: None,
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            cookies: None,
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
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            let builder = builder.with_additional_browser_args(ARGUMENTS);
            match &self.named {
                Some(name) => builder.with_profile_name(name),
                None => builder,
            }
        };
        builder
    }

    /// Before a page loads anything: puts an adopted account's cookies in the place of `wry`'s jar.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub fn settle(&self, view: &wry::WebView) {
        use webkit2gtk::{
            CookieManagerExt, CookiePersistentStorage, WebViewExt, WebsiteDataManagerExt,
        };
        use wry::WebViewExtUnix;
        let Some(cookies) = &self.cookies else { return };
        let manager = view.webview().website_data_manager();
        if let Some(manager) = manager.and_then(|data| data.cookie_manager()) {
            manager.set_persistent_storage(
                &cookies.to_string_lossy(),
                CookiePersistentStorage::Sqlite,
            );
        }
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

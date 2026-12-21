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
        let builder = WebViewBuilder::new_with_web_context(&mut self.context)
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

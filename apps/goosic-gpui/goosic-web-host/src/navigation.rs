//! Only the top document is subject to the playback allowlist. Wry's generic
//! WebKit navigation hook also sees third-party frames and cannot be used here.
#[cfg(any(windows, target_os = "macos"))]
use goosic_shell_support::bridge::allows_player_document;

#[cfg(windows)]
pub fn protect(
    builder: wry::WebViewBuilder<'_>,
    refused: impl Fn() + 'static,
) -> wry::WebViewBuilder<'_> {
    // WebView2 NavigationStarting is top-level. FrameNavigationStarting is separate.
    builder.with_navigation_handler(move |url| {
        let allow = allows_player_document(&url);
        if !allow {
            refused();
        }
        allow
    })
}

#[cfg(target_os = "macos")]
pub fn protect(
    builder: wry::WebViewBuilder<'_>,
    refused: impl Fn() + 'static,
) -> wry::WebViewBuilder<'_> {
    // The development WKWebView exposes main-document commits, not a cancellable
    // frame-aware action. Tear down a foreign document at commit. The bridge's
    // own document-start guard independently prevents observer installation.
    builder.with_on_page_load_handler(move |_, url| {
        if !allows_player_document(&url) {
            refused();
        }
    })
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn protect(view: &wry::WebView, allowed: fn(&str) -> bool, refused: impl Fn() + 'static) {
    use webkit2gtk::{
        glib::prelude::Cast, PolicyDecisionExt, PolicyDecisionType, ResponsePolicyDecision,
        ResponsePolicyDecisionExt, URIResponseExt, WebViewExt,
    };
    use wry::WebViewExtUnix;
    let refused = std::rc::Rc::new(refused);
    let on_load = refused.clone();
    view.webview().connect_load_changed(move |view, event| {
        if matches!(
            event,
            webkit2gtk::LoadEvent::Started | webkit2gtk::LoadEvent::Redirected
        ) {
            if let Some(url) = view.uri() {
                if url.as_str() != "about:blank" && !allowed(&url) {
                    view.stop_loading();
                    on_load();
                }
            }
        }
    });
    view.webview()
        .connect_decide_policy(move |_, decision, kind| {
            if kind != PolicyDecisionType::Response {
                return false;
            }
            let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() else {
                return false;
            };
            if !response.is_main_frame_main_resource() {
                return false;
            }
            let url = response.response().and_then(|r| r.uri());
            if url.as_deref().is_some_and(allowed) {
                return false;
            }
            decision.ignore();
            refused();
            true
        });
}

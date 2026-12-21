//! Playback through `goosic-service` and a hidden official web view.
//!
//! The flow is the Mac shell's (`OfficialPlaybackHost+macOS.swift` and `Models.swift`), cut to
//! what one song needs: read the lease with `state.get`, claim it for `officialWebView` at that
//! generation, load `music.youtube.com/watch?v=…` in a hidden WKWebView with the shared observer
//! script stamped with the new generation, check every bridge message with the shared
//! `rejection_reason`, and report each accepted one to Rust as `playback.sample` with a
//! lease-wide sequence. Rust stays the authority: nothing loads until the claim is granted, and an
//! advertisement is reported as an `advertisement` marker, never skipped.
//!
//! What the spike leaves out, and the Swift host has: the navigation policy, the volume
//! bootstrap, Now Playing, stall recovery and page-swap handling. The web view uses the guest
//! profile; a signed-in profile is the same call with the account's `webkitProfileId`, but WebKit
//! keeps data stores per app, so this binary cannot see the installed app's sign-in.

use std::sync::Arc;

use futures::channel::mpsc::UnboundedSender;
use goosic_protocol::{Owner, RequestPayload};
use goosic_shell_support::{bridge, ServiceClient, ServiceClientBuilder};

/// What the shell shows about playback.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub line: String,
    pub generation: Option<u64>,
    pub state: String,
    pub position: f64,
    pub duration: f64,
    pub advertisement: bool,
    pub samples_accepted: u64,
    pub rejected: u64,
}

pub enum Update {
    Line(String),
    Granted(u64),
    Accepted {
        state: String,
        position: f64,
        duration: f64,
        advertisement: bool,
    },
    SampleAcknowledged,
    Rejected(String),
}

pub fn spawn_service() -> anyhow::Result<ServiceClient> {
    let path = crate::paths::service();
    Ok(ServiceClientBuilder::new(path)
        .request_id_prefix("gpui")
        .spawn()?)
}

/// `state.get`, then `playback.claim` at the generation it reported. Calls `granted` with the
/// generation Rust issued, only if Rust actually gave the lease to the official web view.
pub fn claim(client: &Arc<ServiceClient>, updates: UnboundedSender<Update>) {
    let client_for_claim = Arc::clone(client);
    let _ = updates.unbounded_send(Update::Line("Reading the playback lease…".into()));
    client.send("state.get", RequestPayload::default(), move |result| {
        let generation = match result {
            Ok(response) => response
                .payload
                .and_then(|payload| payload.state)
                .map(|state| state.generation)
                .unwrap_or(0),
            Err(error) => {
                let _ = updates.unbounded_send(Update::Line(format!("state.get failed: {error}")));
                return;
            }
        };
        let payload = RequestPayload {
            owner: Some(Owner::OfficialWebView),
            generation: Some(generation),
            ..Default::default()
        };
        let _ = updates.unbounded_send(Update::Line(format!(
            "Claiming officialWebView at generation {generation}…"
        )));
        client_for_claim.send("playback.claim", payload, move |result| match result {
            Ok(response) => {
                let state = response.payload.and_then(|payload| payload.state);
                match state {
                    Some(state) if state.owner == Owner::OfficialWebView => {
                        let _ = updates.unbounded_send(Update::Granted(state.generation));
                    }
                    _ => {
                        let _ = updates.unbounded_send(Update::Line(
                            "Rust did not grant the officialWebView claim.".into(),
                        ));
                    }
                }
            }
            Err(error) => {
                let _ =
                    updates.unbounded_send(Update::Line(format!("playback.claim failed: {error}")));
            }
        });
    });
}

pub fn report_sample(
    client: &ServiceClient,
    generation: u64,
    sequence: u64,
    advertisement: bool,
    updates: UnboundedSender<Update>,
) {
    let payload = RequestPayload {
        owner: Some(Owner::OfficialWebView),
        generation: Some(generation),
        sequence: Some(sequence),
        marker: Some(
            if advertisement {
                "advertisement"
            } else {
                "audio"
            }
            .into(),
        ),
        ..Default::default()
    };
    client.send("playback.sample", payload, move |result| {
        let update = match result {
            Ok(_) => Update::SampleAcknowledged,
            Err(error) => Update::Rejected(format!("playback.sample: {error}")),
        };
        let _ = updates.unbounded_send(update);
    });
}

/// Validates one bridge message for the current load. Owns the per-load identity and the
/// lease-wide sequence, as `OfficialPlaybackHost` does.
pub struct Load {
    pub token: String,
    pub generation: u64,
    pub video_id: String,
    last_page_sequence: u64,
    pub lease_sequence: u64,
    pub heard_playing: bool,
    pub play_requests: u32,
}

impl Load {
    pub fn new(generation: u64, video_id: &str) -> Self {
        Self {
            token: uuid::Uuid::new_v4().to_string(),
            generation,
            video_id: video_id.to_owned(),
            last_page_sequence: 0,
            lease_sequence: 0,
            heard_playing: false,
            play_requests: 0,
        }
    }

    pub fn observer_script(&self) -> String {
        bridge::observer_script(&self.token, self.generation, &self.video_id)
    }

    /// The event, if it belongs to this load and is believable; otherwise why not.
    pub fn accept(&mut self, body: &[u8]) -> Result<bridge::BridgeEvent, String> {
        let event = bridge::parse_event(body).ok_or("an invalid bridge message")?;
        if let Some(reason) = bridge::rejection_reason(
            &event,
            Some(&self.token),
            Some(self.generation),
            Some(&self.video_id),
            self.last_page_sequence,
        ) {
            return Err(reason);
        }
        self.last_page_sequence = event.sequence;
        self.lease_sequence += 1;
        if event.state == "playing" {
            self.heard_playing = true;
        }
        Ok(event)
    }
}

#[cfg(target_os = "macos")]
pub mod mac {
    //! The hidden WKWebView. Configured as `OfficialPlaybackHost.makeWebView` configures it.

    use futures::channel::mpsc::UnboundedSender;
    use goosic_shell_support::bridge;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, ProtocolObject};
    use objc2::{
        define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
    };
    use objc2_app_kit::NSView;
    use objc2_foundation::{
        NSJSONSerialization, NSJSONWritingOptions, NSObjectProtocol, NSPoint, NSRect, NSSize,
        NSString, NSURLRequest, NSURL, NSUUID,
    };
    use objc2_web_kit::{
        WKAudiovisualMediaTypes, WKScriptMessage, WKScriptMessageHandler, WKUserContentController,
        WKUserScript, WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration,
        WKWebsiteDataStore,
    };

    /// A bridge message that passed the origin check, as JSON bytes.
    pub struct Message(pub Vec<u8>);

    pub struct HandlerIvars {
        messages: UnboundedSender<Message>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "GoosicGpuiSpikeBridgeHandler"]
        #[ivars = HandlerIvars]
        struct BridgeHandler;

        unsafe impl NSObjectProtocol for BridgeHandler {}

        unsafe impl WKScriptMessageHandler for BridgeHandler {
            #[unsafe(method(userContentController:didReceiveScriptMessage:))]
            fn did_receive(
                &self,
                _controller: &WKUserContentController,
                message: &WKScriptMessage,
            ) {
                // The same origin rule as `handleMessage`: the main frame of
                // https://music.youtube.com and nothing else.
                let frame = unsafe { message.frameInfo() };
                if !unsafe { frame.isMainFrame() } {
                    return;
                }
                let origin = unsafe { frame.securityOrigin() };
                let protocol = unsafe { origin.protocol() }.to_string();
                let host = unsafe { origin.host() }.to_string();
                let port = unsafe { origin.port() };
                if protocol != "https"
                    || host != bridge::ALLOWED_HOST
                    || !(port == 0 || port == 443)
                {
                    return;
                }
                let body = unsafe { message.body() };
                let Ok(data) = (unsafe {
                    NSJSONSerialization::dataWithJSONObject_options_error(
                        &body,
                        NSJSONWritingOptions::empty(),
                    )
                }) else {
                    return;
                };
                let _ = self.ivars().messages.unbounded_send(Message(data.to_vec()));
            }
        }
    );

    impl BridgeHandler {
        fn new(mtm: MainThreadMarker, messages: UnboundedSender<Message>) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(HandlerIvars { messages });
            unsafe { msg_send![super(this), init] }
        }
    }

    pub struct OfficialHost {
        web_view: Retained<WKWebView>,
        _handler: Retained<BridgeHandler>,
    }

    impl OfficialHost {
        /// Creates the web view inside `parent` (the GPUI window's NSView) at one pixel, so it is
        /// in a window — WebKit throttles a page that is not — without being seen.
        ///
        /// # Safety
        /// `parent` must be a live NSView, used on the main thread.
        pub unsafe fn new(
            parent: *mut std::ffi::c_void,
            observer_script: &str,
            video_id: &str,
            messages: UnboundedSender<Message>,
        ) -> Self {
            let mtm = MainThreadMarker::new().expect("main thread");
            let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
            unsafe {
                // `NSUUID::from_bytes` trips objc2's encoding check on macOS 27; the string form
                // is the same identifier.
                let profile = NSUUID::initWithUUIDString(
                    NSUUID::alloc(),
                    &NSString::from_str(&bridge::GUEST_PROFILE_ID.to_string()),
                )
                .expect("guest profile UUID");
                let store = WKWebsiteDataStore::dataStoreForIdentifier(&profile, mtm);
                configuration.setWebsiteDataStore(&store);
                configuration.setApplicationNameForUserAgent(Some(&NSString::from_str(
                    bridge::SAFARI_USER_AGENT_SUFFIX,
                )));
                // The listener pressed play in Goosic; that gesture does not reach the page.
                configuration
                    .setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::None);
            }
            let handler = BridgeHandler::new(mtm, messages);
            let controller = unsafe { configuration.userContentController() };
            unsafe {
                controller.addScriptMessageHandler_name(
                    ProtocolObject::from_ref(&*handler),
                    &NSString::from_str(bridge::HANDLER_NAME),
                );
                let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(observer_script),
                    WKUserScriptInjectionTime::AtDocumentEnd,
                    true,
                );
                controller.addUserScript(&script);
            }
            let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(1., 1.));
            let web_view = unsafe {
                WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &configuration)
            };
            let parent: &NSView = unsafe { &*(parent as *const NSView) };
            parent.addSubview(&web_view);
            let url = format!("https://{}/watch?v={video_id}", bridge::ALLOWED_HOST);
            unsafe {
                let url = NSURL::URLWithString(&NSString::from_str(&url)).expect("watch URL");
                let request = NSURLRequest::requestWithURL(&url);
                web_view.loadRequest(&request);
            }
            Self {
                web_view,
                _handler: handler,
            }
        }

        pub fn evaluate(&self, script: &str) {
            unsafe {
                self.web_view
                    .evaluateJavaScript_completionHandler(&NSString::from_str(script), None);
            }
        }
    }
}

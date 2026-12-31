//! What the Mac asks of an app that GPUI does not wrap: putting the window away and bringing it back,
//! sleep, the About panel, updates through Sparkle, and what the SwiftUI app left behind.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use futures::channel::mpsc::{self, UnboundedReceiver};
use goosic_shell_support::updates::{sparkle_channels, UpdateChannel};
use gpui::{App, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSView, NSWindow, NSWindowButton, NSWorkspace, NSWorkspaceDidWakeNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    ns_string, NSBundle, NSNotification, NSObject, NSSet, NSString, NSUserDefaults,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::preferences::Preferences;

// ---- Windows --------------------------------------------------------------------------------------

fn native(window: &Window) -> Option<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    // SAFETY: the view of a window that is open, on the main thread, where GPUI runs.
    unsafe { handle.ns_view.cast::<NSView>().as_ref() }.window()
}

/// Takes the window off the screen without closing it, so what it holds, the music included,
/// goes on.
pub fn put_away(window: &Window) {
    if let Some(window) = native(window) {
        window.orderOut(None);
    }
}

/// Once GPUI is free: a window coming forward calls it back for a frame at once.
pub fn bring_back(window: &Window, cx: &App) {
    if let Some(window) = native(window) {
        cx.spawn(async move |_| {
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            window.makeKeyAndOrderFront(None);
        })
        .detach();
    }
}

/// Close, Minimise and Zoom, `shown` of the way. The mini player has them only while it is
/// pointed at. `place` is where the window has them.
pub fn fade_window_buttons(window: &Window, shown: f32, place: gpui::Point<gpui::Pixels>) {
    let Some(native) = native(window) else {
        return;
    };
    // One that cannot be seen would still take a press.
    let hidden = shown <= 0. && goosic_gpui_kit::system::previews_windows();
    let mut returns = false;
    for button in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = native.standardWindowButton(button) {
            button.setAlphaValue(shown.into());
            if button.isHidden() != hidden {
                returns |= !hidden;
                button.setHidden(hidden);
            }
        }
    }
    if returns {
        // AppKit lays out a button that comes back, in its own place, once this frame is done.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, _| window.set_traffic_light_position(place));
            window.refresh();
        });
    }
}

pub enum Ask {
    Close,
    Minimize,
    Zoom,
}

/// Asks the window that has the keyboard, the mini player's included, what its buttons would.
pub fn key_window(ask: Ask) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    if let Some(window) = NSApplication::sharedApplication(main).keyWindow() {
        match ask {
            Ask::Close => window.performClose(None),
            Ask::Minimize => window.performMiniaturize(None),
            Ask::Zoom => window.performZoom(None),
        }
    }
}

pub fn about() {
    if let Some(main) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(main);
        app.orderFrontStandardAboutPanel(None);
    }
}

// ---- Sleep ----------------------------------------------------------------------------------------

/// Says `true` as the Mac goes to sleep and `false` as it wakes with someone at it.
pub fn watch_sleep() -> UnboundedReceiver<bool> {
    let (tell, told) = mpsc::unbounded();
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: the system's own constants.
    let names = unsafe {
        [
            (NSWorkspaceWillSleepNotification, true),
            (NSWorkspaceDidWakeNotification, false),
        ]
    };
    for (name, sleeping) in names {
        let tell = tell.clone();
        let heard = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
            let _ = tell.unbounded_send(sleeping);
        });
        // SAFETY: the block takes what the call documents. The app listens for as long as it runs.
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &heard)
        };
        std::mem::forget(observer);
    }
    told
}

// ---- Accessibility --------------------------------------------------------------------------------

/// What System Settings, Accessibility, Display asks for.
pub fn accessibility() -> crate::accessibility::System {
    let workspace = NSWorkspace::sharedWorkspace();
    // SAFETY: three properties of NSWorkspace, each a BOOL.
    unsafe {
        crate::accessibility::System {
            reduce_motion: msg_send![&workspace, accessibilityDisplayShouldReduceMotion],
            reduce_transparency: msg_send![
                &workspace,
                accessibilityDisplayShouldReduceTransparency
            ],
            increase_contrast: msg_send![&workspace, accessibilityDisplayShouldIncreaseContrast],
        }
    }
}

/// Says when any of it changes.
pub fn watch_accessibility() -> UnboundedReceiver<()> {
    let (tell, told) = mpsc::unbounded();
    let heard = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
        let _ = tell.unbounded_send(());
    });
    let name = ns_string!("NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification");
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: the block takes what the call documents. The app listens for as long as it runs.
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &heard)
    };
    std::mem::forget(observer);
    told
}

// ---- Updates --------------------------------------------------------------------------------------

struct Channel(Cell<UpdateChannel>);

define_class!(
    // SAFETY: NSObject asks nothing of a subclass, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Channel]
    struct UpdaterDelegate;

    impl UpdaterDelegate {
        /// Sparkle's question (`SPUUpdaterDelegate`): which channels, besides the stable items that
        /// name none, this copy may install from.
        #[unsafe(method_id(allowedChannelsForUpdater:))]
        fn allowed(&self, _: &AnyObject) -> Retained<NSSet<NSString>> {
            let names: Vec<_> = sparkle_channels(self.ivars().0.get())
                .iter()
                .map(|name| NSString::from_str(name))
                .collect();
            NSSet::from_retained_slice(&names)
        }
    }
);

struct Updater {
    controller: Retained<AnyObject>,
    delegate: Retained<UpdaterDelegate>,
}

thread_local! {
    static UPDATER: RefCell<Option<Updater>> = const { RefCell::new(None) };
}

/// Whether this copy is one Sparkle can replace: a packaged app that carries it, a signed feed and
/// the key to check it with.
pub fn updates_itself() -> bool {
    let bundle = NSBundle::mainBundle();
    let text = |key: &NSString| {
        let value = bundle.objectForInfoDictionaryKey(key)?;
        Some(value.downcast_ref::<NSString>()?.to_string())
    };
    text(ns_string!("SUFeedURL")).is_some_and(|url| url.starts_with("https://"))
        && text(ns_string!("SUPublicEDKey")).is_some_and(|key| !key.is_empty())
}

/// Starts Sparkle once the listener's channel is known, so that the check at launch cannot run on
/// the wrong one, and follows the channel afterwards.
pub fn follow_updates(channel: &str) {
    let channel = UpdateChannel::parse(channel);
    if !updates_itself() {
        return;
    }
    UPDATER.with_borrow_mut(|updater| match updater {
        None => *updater = start(channel),
        Some(updater) if updater.delegate.ivars().0.get() != channel => {
            updater.delegate.ivars().0.set(channel);
            // Joining the experimental channel looks for its newest release straight away. Leaving
            // it never goes back a version.
            if channel == UpdateChannel::Experimental {
                // SAFETY: Sparkle's documented properties and methods, on the main thread.
                unsafe {
                    let updater: Retained<AnyObject> = msg_send![&updater.controller, updater];
                    let busy: bool = msg_send![&updater, sessionInProgress];
                    if !busy {
                        let _: () = msg_send![&updater, checkForUpdatesInBackground];
                    }
                }
            }
        }
        Some(_) => {}
    });
}

/// Sparkle is found in the bundle and not linked, so that a development build needs none.
fn start(channel: UpdateChannel) -> Option<Updater> {
    let main = MainThreadMarker::new()?;
    let folder = NSBundle::mainBundle().privateFrameworksPath()?;
    let path = format!("{folder}/Sparkle.framework");
    let Some(sparkle) = NSBundle::bundleWithPath(&NSString::from_str(&path)) else {
        log::warn!("Sparkle is not in this app");
        return None;
    };
    // SAFETY: the framework this app was packaged and signed with.
    if !unsafe { sparkle.load() } {
        log::warn!("Sparkle did not load");
        return None;
    }
    let Some(class) = AnyClass::get(c"SPUStandardUpdaterController") else {
        log::warn!("Sparkle has no updater");
        return None;
    };
    let delegate = UpdaterDelegate::alloc(main).set_ivars(Channel(Cell::new(channel)));
    // SAFETY: NSObject's initialiser, then Sparkle's documented one. The controller holds its
    // delegate weakly, so both are kept together.
    unsafe {
        let delegate: Retained<UpdaterDelegate> = msg_send![super(delegate), init];
        let controller: objc2::rc::Allocated<AnyObject> = msg_send![class, alloc];
        let controller: Retained<AnyObject> = msg_send![
            controller,
            initWithStartingUpdater: true,
            updaterDelegate: &*delegate,
            userDriverDelegate: None::<&AnyObject>,
        ];
        log::info!("updates: started");
        Some(Updater {
            controller,
            delegate,
        })
    }
}

/// Looks for an update now, and says so either way.
pub fn check_for_updates() {
    UPDATER.with_borrow(|updater| {
        if let Some(updater) = updater {
            // SAFETY: Sparkle's own action, which takes any sender. It opens its windows later.
            unsafe {
                let _: () = msg_send![
                    &updater.controller,
                    performSelector: sel!(checkForUpdates:),
                    withObject: None::<&AnyObject>,
                    afterDelay: 0f64,
                ];
            }
        }
    });
}

// ---- What the SwiftUI app left --------------------------------------------------------------------

/// The settings the SwiftUI app kept in its defaults, which are this app's too once it is packaged
/// under the same identifier. They are read and left as they are.
#[cfg_attr(test, allow(dead_code))]
pub fn swift_preferences() -> Preferences {
    let kept = NSUserDefaults::standardUserDefaults();
    let searches = kept
        .stringArrayForKey(ns_string!("goosic.recentSearches"))
        .unwrap_or_default();
    Preferences {
        recent_searches: searches.iter().map(|search| search.to_string()).collect(),
        debug_mode: kept.boolForKey(ns_string!("goosic.debugMode")),
        discord_status: kept.boolForKey(ns_string!("goosic.discordStatus")),
        ..Default::default()
    }
}

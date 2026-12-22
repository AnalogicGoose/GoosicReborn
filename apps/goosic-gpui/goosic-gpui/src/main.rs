//! Goosic's shell for macOS, Windows and Linux. See docs/GPUI_SHELL_PLAN.md.
//!
//! Development switches: `GOOSIC_KIT_GALLERY=1` opens the kit's gallery instead of the shell,
//! `GOOSIC_START_ROUTE` opens on another page, `GOOSIC_WINDOW=1280x816` sets the size,
//! `GOOSIC_GLASS_TINT=0.5` sets the glass from clear (0) to tinted (1), and
//! `GOOSIC_DEMO_SONG=<video id>` plays one song until the queue is connected.

// An installed app has no console window behind it. A development build keeps its log there.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accessibility;
mod appearance;
mod artwork;
mod backdrop;
mod bleed;
mod covers;
mod dialog;
mod discord;
mod former;
mod frame;
mod full_player;
mod gallery;
mod hero;
mod logging;
mod lyric_text;
mod lyrics_view;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod menu_bar;
mod menus;
mod mini_player;
mod page;
mod paths;
mod player;
mod player_bar;
mod preferences;
mod queue_panel;
mod saved_queue;
mod search;
mod settings;
mod shell;
mod shortcuts;
mod sidebar;
// The Mac opens the copy that is running.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod single;
// The Mac has Sparkle.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod updater;

use goosic_gpui_kit::{Size, Theme};
use gpui::{
    point, prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions,
};
use gpui_platform::application;

use shell::Shell;

/// The desktop file's name, which is how a Linux desktop finds the icon, groups the windows under
/// one app, and lets one of them be brought to the front. Every window of Goosic carries it.
pub const APP_ID: &str = "io.github.analogicgoose.Goosic";

fn main() {
    #[cfg(not(target_os = "macos"))]
    let Some(held) = single::hold() else {
        return;
    };
    logging::start();
    #[cfg(not(any(windows, target_os = "macos")))]
    former::bring_over();
    let app = application().with_assets(goosic_gpui_kit::Assets);
    // The Dock icon of an app whose window is closed opens it again.
    #[cfg(target_os = "macos")]
    app.on_reopen(|cx| {
        if let Some(main) = cx.windows().first() {
            let _ = main.update(cx, |_, window, cx| mac::bring_back(window, cx));
        }
    });
    app.run(move |cx: &mut App| {
        artwork::install(cx);
        updater::install(cx);
        goosic_gpui_kit::init(cx);
        #[cfg(target_os = "macos")]
        menu_bar::install(cx);
        preferences::Preferences::install(cx);
        accessibility::start(cx);
        if std::env::var_os("GOOSIC_KIT_GALLERY").is_some() {
            gallery::open(cx);
            return;
        }
        // Replaced by the window's own appearance as soon as there is a window.
        cx.set_global(Theme::new(false));
        let (width, height) = std::env::var("GOOSIC_WINDOW")
            .ok()
            .and_then(|text| {
                let (width, height) = text.split_once('x')?;
                Some((width.parse().ok()?, height.parse().ok()?))
            })
            .unwrap_or((1280., 800.));
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // No title bar of the system's: `frame` has what replaces it. The point is
                // where the Mac's own window keeps its three buttons.
                titlebar: Some(TitlebarOptions {
                    title: Some("Goosic".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(19.), px(19.))),
                }),
                app_id: Some(APP_ID.into()),
                window_decorations: Some(WindowDecorations::Client),
                window_min_size: Some(size(Size::WINDOW_MIN_WIDTH, Size::WINDOW_MIN_HEIGHT)),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Shell::new(window, cx)),
        );
        cx.spawn(async move |cx| match opened.await {
            #[cfg(not(target_os = "macos"))]
            Ok(window) => cx.update(|cx| {
                if let Some(held) = held {
                    single::answer(held, window.into(), cx);
                }
            }),
            #[cfg(target_os = "macos")]
            Ok(_) => {}
            Err(error) => {
                log::error!("the window did not open: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}

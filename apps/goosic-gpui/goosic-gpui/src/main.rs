//! Goosic's shell for macOS, Windows and Linux. See docs/GPUI_SHELL_PLAN.md.
//!
//! Development switches: `GOOSIC_KIT_GALLERY=1` opens the kit's gallery instead of the shell,
//! `GOOSIC_START_ROUTE` opens on another page, `GOOSIC_WINDOW=1280x816` sets the size,
//! `GOOSIC_GLASS_TINT=0.5` sets the glass from clear (0) to tinted (1),
//! `GOOSIC_BLUR=1` or `0` has the mini player take the desktop behind it to be blurred or not,
//! `GOOSIC_TODAY=2026-12-25` sets the date the Christmas greeting goes by, and
//! `GOOSIC_DEMO_SONG=<video id>` plays one song until the queue is connected.

// An installed app has no console window behind it. A development build keeps its log there.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accessibility;
mod announcements;
mod appearance;
mod artwork;
mod artwork_attempt;
mod backdrop;
mod background_bar;
mod backgrounds;
mod bleed;
mod carry;
mod christmas;
mod covers;
mod desktop;
mod dialog;
mod discord;
mod files;
mod fonts;
mod former;
mod frame;
mod full_player;
mod gallery;
mod graphics;
mod hero;
mod library_order;
mod library_return;
mod logging;
mod lyric_text;
mod lyric_text_size;
mod lyrics_view;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod menu_bar;
mod menus;
mod mini_player;
mod on_air;
mod page;
mod page_art;
use goosic_gpui::paths;
mod player;
mod player_bar;
mod power;
mod preferences;
mod queue_panel;
mod quick_actions;
mod saved_queue;
mod search;
mod session;
mod settings;
mod shell;
mod shortcuts;
mod sidebar;
// The Mac opens the copy that is running.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod single;
#[cfg(not(target_os = "macos"))]
mod tray;
// The Mac has Sparkle.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod updater;
mod veil;
mod whats_new;

use goosic_gpui_kit::Theme;
use gpui::App;
use gpui_platform::application;

use session::Session;

fn main() {
    #[cfg(not(target_os = "macos"))]
    let Some(held) = single::hold() else {
        return;
    };
    logging::start();
    #[cfg(not(any(windows, target_os = "macos")))]
    former::bring_over();
    let initial_prefs = preferences::Preferences::peek();
    let initial_power = power::read();
    graphics::configure_at_startup(&initial_prefs.graphics, initial_power);
    let app = application()
        .with_assets(goosic_gpui_kit::Assets)
        .with_quit_mode(gpui::QuitMode::Explicit);
    // The Dock icon of an app whose window is closed opens it again.
    #[cfg(target_os = "macos")]
    app.on_reopen(|cx| {
        if let Some(session) = Session::running(cx) {
            let _ = session.update(cx, |session, cx| session.open_or_focus_main(cx));
        }
    });
    app.run(move |cx: &mut App| {
        fonts::install(cx);
        artwork::install(cx);
        updater::install(cx);
        goosic_gpui_kit::init(cx);
        quick_actions::init(cx);
        #[cfg(target_os = "macos")]
        menu_bar::install(cx);
        preferences::Preferences::install(cx);
        appearance::preview_windows(cx);
        announcements::follow(cx);
        power::start(cx, initial_power);
        graphics::install(initial_prefs.graphics.clone(), cx);
        accessibility::start(cx);
        if std::env::var_os("GOOSIC_KIT_GALLERY").is_some() {
            gallery::open(cx);
            return;
        }
        // Replaced by the window's own appearance as soon as there is a window.
        cx.set_global(Theme::new(false));
        let session = Session::start(cx);
        #[cfg(not(target_os = "macos"))]
        if let Some(held) = held {
            let show = session.downgrade();
            single::answer(
                held,
                move |cx| {
                    let _ = show.update(cx, |session, cx| session.open_or_focus_main(cx));
                },
                cx,
            );
        }
        session.update(cx, |session, cx| session.open_or_focus_main(cx));
        cx.activate(true);
    });
}

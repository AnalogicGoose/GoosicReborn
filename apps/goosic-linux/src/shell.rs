//! The shell's state for the life of the application, and the window it shows.
//!
//! The service connection belongs to the application rather than to a window, because closing the
//! window will not end the conversation once the shell plays in the background. Navigation lives
//! in a `Browser`, playback in a `Player` and lyrics in a `Lyrics`, all of which decide without
//! GTK; this file carries answers from the service and the renderer into them, and redraws.
//!
//! Every playback change goes through Rust first. The shell asks for the lease, and only once it is
//! granted does a renderer load anything; it releases the lease only after the renderer has been
//! quiesced, so there is no moment when a page plays that Rust does not know about.
//!
//! One discipline runs through the whole file: no host is called and nothing is redrawn while a
//! `RefCell` borrow is open. Hosts report back synchronously, and a report that finds the state
//! already borrowed is a panic rather than a bug report.

use goosic_shell_support::update_feed::Wanted;
use goosic_shell_support::updates::UpdateChannel;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::time::{Instant, SystemTime};

use goosic_protocol::{
    AccountUpsert, AccountsSnapshot, CatalogPage, Owner, PreferencesPatch, RequestPayload,
    ResponseEnvelope, SettingsSnapshot,
};
use goosic_shell_support::bridge::BridgeEvent;
use goosic_shell_support::catalog::{PageView, Track};
use goosic_shell_support::login::{self, LoginResult};
use goosic_shell_support::navigation::{
    CatalogKey, EntityReference, PlaybackTransition, Route, SearchFilter, Theme,
};
use goosic_shell_support::page_swap::{decide_early_switch, EarlySwitch, EarlySwitchDecision};
use goosic_shell_support::playback::{
    believes_sample, clamp_seek, clamp_volume, is_seekable, merge_preferences, resume_position,
    start_watch, volume_sync, PendingSeek, PlaybackInterruption, ReportedSample, StallStep,
    StartWatchAction, VolumeSync, WatchChange, WatchSample, PREFERENCE_SAVE_DELAY,
};
use goosic_shell_support::queue_engine::{launch_kind_for, Command, Effect, LaunchKind};
use goosic_shell_support::saved_queue::SavedQueue;
use goosic_shell_support::{ServiceClient, TransportError};
use gtk::prelude::*;
use gtk::{gio, glib};
use serde_json::json;
use uuid::Uuid;

use crate::artwork::ArtworkCache;
use crate::backdrop::ArtworkBackdrop;
use crate::background::Background;
use crate::discord::{DiscordActivity, DiscordPresence};
use crate::full_player::FullPlayer;
use crate::glass::{GlassFrame, GlassGroup, GlassKind};
use crate::layout;
use crate::login_host::{LoginHandlers, LoginHost};
use crate::lyrics::{decode_imported_lyrics, Lyrics};
use crate::mini_player::{MiniPlayer, Pane as MiniPane};
use crate::mpris::{Mpris, MprisHandlers};
use crate::official_host::{self, OfficialHost};
use crate::page_cache::{self, PageCache, Verdict};
use crate::page_toolbar::{PageMenu, PageToolbar};
use crate::pages::LibrarySection;
use crate::pages::{Browser, ShellFacts};
use crate::personal_host::PersonalHost;
use crate::playback::{queue_track, Player, Recovery, RendererLoss};
use crate::player_bar::{BarActions, PlayerBar};
use crate::side_panels::{LyricsPanel, PanelSwitch, QueueEdit, QueuePanel};
use crate::sidebar_prefs::{Pin, SidebarPrefs};
use crate::status_icon::{StatusIcon, TrayHandlers};
use crate::system_sleep::{hold_clock, SystemSleep};
use crate::web_profile;
use crate::{bridge, service, theme, ui};

#[path = "shell_presentation.rs"]
mod presentation;

type Answer = Result<ResponseEnvelope, TransportError>;

const PENDING: &str = "A playback change is still being confirmed; try again in a moment.";
const IN_ADVERTISEMENT: &str =
    "Track changes are unavailable while the official player shows an advertisement.";
const ACCOUNT_CHANGING: &str = "Playback is unavailable while the account changes.";

pub struct Shell {
    pub window: gtk::ApplicationWindow,
    client: Option<ServiceClient>,
    browser: RefCell<Browser>,
    player: RefCell<Player>,
    lyrics: RefCell<Lyrics>,
    facts: RefCell<ShellFacts>,
    queue_visible: Cell<bool>,
    full_open: Cell<bool>,
    sidebar_open: Cell<bool>,
    /// Whether the sidebar was docked at the last layout, so a resize keeps the listener's choice
    /// until the window crosses the docking width. None before the first layout.
    sidebar_docked: Cell<Option<bool>>,
    layout_size: Cell<(i32, i32)>,
    main: gtk::Box,
    content: gtk::Box,
    glass: GlassGroup,
    sidebar: ui::Sidebar,
    sidebar_glass: GlassFrame,
    sidebar_toggle_glass: GlassFrame,
    /// Back, Find, Share and More over an album, playlist or artist page.
    page_toolbar: PageToolbar,
    backdrop: ArtworkBackdrop,
    full_player: FullPlayer,
    mini_player: Rc<MiniPlayer>,
    discord: DiscordPresence,
    now_playing: crate::now_playing::NowPlayingNotifier,
    /// Destinations hidden from the sidebar, and what is pinned to it.
    sidebar_prefs: RefCell<SidebarPrefs>,
    /// A card's Play or Shuffle, waiting for the page it opened to have its songs.
    pending_play: RefCell<Option<(CatalogKey, bool)>>,
    /// The shell itself, for work that has to wait for an idle moment.
    me: Weak<Shell>,
    /// Counts notices, so an older notice's timer leaves a newer one alone.
    notice_serial: Cell<u64>,
    official: Rc<OfficialHost>,
    personal: Rc<PersonalHost>,
    /// The last copy of each page seen, so going back is instant, as on macOS and Windows.
    saved_pages: PageCache,
    mpris: Rc<Mpris>,
    background: Rc<Background>,
    /// Pauses when the computer goes to sleep, as macOS and Windows do.
    _system_sleep: SystemSleep,
    status_icon: Rc<StatusIcon>,
    login: RefCell<Option<Rc<LoginHost>>>,
    /// The epoch of the accounts snapshot on screen, so a late answer cannot replace a newer one.
    account_epoch: Cell<u64>,
    catalog_epoch: Cell<u64>,
    accounts_read: Cell<bool>,
    /// What the queue file last said, as [`Player::saved_queue_version`] counts it, so an
    /// unchanged queue is not written again. `None` until last run's queue has been restored,
    /// because writing before then would replace it with this run's empty one.
    saved_queue_version: Cell<Option<(u64, Option<u64>)>>,
    rows: gio::ListStore,
    scroller: gtk::ScrolledWindow,
    search_bar: gtk::Box,
    find_bar: GlassFrame,
    find_entry: gtk::SearchEntry,
    bar: PlayerBar,
    bar_glass: GlassFrame,
    side: gtk::Box,
    side_glass: GlassFrame,
    queue_panel: QueuePanel,
    lyrics_panel: LyricsPanel,
    panel_switch: PanelSwitch,
    diagnostics: RefCell<String>,
    pending_preferences: RefCell<Option<PreferencesPatch>>,
    preference_token: Cell<u64>,
    theme_subscription: RefCell<Option<gio::SignalSubscription>>,
    sleep_deadline: Cell<Option<Instant>>,
    sleep_end_track: RefCell<Option<String>>,
    /// The clocks that only run while they have something to do. An idle Goosic woke about 31
    /// times a second for them before, with nothing on screen moving.
    clocks: RefCell<Clocks>,
}

/// The timers [`Shell::keep_clocks`] starts on demand. Each one stops itself once it has nothing
/// left to do, and clears its slot so the next change can start it again.
#[derive(Default)]
struct Clocks {
    /// 30 frames a second for the lyric sweep, while lyrics show and a song plays.
    lyrics: Option<glib::SourceId>,
    /// Once a second while a sleep timer runs or Clear Up Next can still be undone.
    countdown: Option<glib::SourceId>,
    /// A queue write a few seconds after the queue last changed.
    queue_save: Option<glib::SourceId>,
}

/// What the stall recovery asks of the official player once a sample has been handled.
enum StallAction {
    /// Seek to this position: in place to restart a frozen stream, or back to where a reloaded
    /// song stopped.
    Seek(f64),
    /// Load the same song again under the lease already held.
    Reload,
}

impl Shell {
    /// Builds the window, starts the service and asks it to say hello.
    pub fn start(app: &gtk::Application) -> Rc<Shell> {
        theme::install();
        let launched = service::launch();
        web_profile::clear_abandoned_staging();
        let artwork = ArtworkCache::new();
        let shell = Rc::new_cyclic(|weak: &Weak<Shell>| {
            let glass = GlassGroup::new();
            let discord = DiscordPresence::start();
            let initial_discord = discord.is_enabled();
            let now_playing = crate::now_playing::NowPlayingNotifier::start();
            let initial_now_playing = now_playing.is_enabled();
            let actions = Rc::new(ui::Actions {
                navigate: Box::new(forward(weak, Shell::navigate)),
                open: Box::new(forward(weak, Shell::open)),
                play: Box::new({
                    let weak = weak.clone();
                    move |track, context| {
                        if let Some(shell) = weak.upgrade() {
                            shell.play(track, context);
                        }
                    }
                }),
                shuffle_play: Box::new(forward(weak, Shell::shuffle_play)),
                play_all: Box::new(forward(weak, Shell::play_all)),
                start_radio_for: Box::new(forward(weak, Shell::start_radio_for)),
                retry: Box::new(forward_unit(weak, Shell::retry)),
                back: Box::new(forward_unit(weak, Shell::back)),
                set_theme: Box::new(forward(weak, Shell::set_theme)),
                set_hide_explicit: Box::new(forward(weak, Shell::set_hide_explicit)),
                set_start_page: Box::new(forward(weak, Shell::set_start_page)),
                set_reduce_motion: Box::new(forward(weak, Shell::set_reduce_motion)),
                set_artwork_background: Box::new(forward(weak, Shell::set_artwork_background)),
                set_discord_status: Box::new(forward(weak, Shell::set_discord_status)),
                set_now_playing_notifications: Box::new(forward(
                    weak,
                    Shell::set_now_playing_notifications,
                )),
                play_entity: Box::new({
                    let weak = weak.clone();
                    move |entity, shuffle| {
                        if let Some(shell) = weak.upgrade() {
                            shell.play_entity(entity, shuffle);
                        }
                    }
                }),
                toggle_pin: Box::new(forward(weak, Shell::toggle_pin)),
                is_pinned: Box::new({
                    let weak = weak.clone();
                    move |kind, id| {
                        weak.upgrade()
                            .is_some_and(|shell| shell.sidebar_prefs.borrow().is_pinned(kind, id))
                    }
                }),
                edit_sidebar: Box::new(forward_unit(weak, Shell::edit_sidebar)),
                set_launch_at_login: Box::new(forward(weak, Shell::set_launch_at_login)),
                set_debug_mode: Box::new(forward(weak, Shell::set_debug_mode)),
                toggle_autoplay: Box::new(forward_unit(weak, Shell::toggle_autoplay)),
                toggle_shuffle: Box::new(forward_unit(weak, Shell::toggle_shuffle)),
                import_legacy: Box::new(forward_unit(weak, Shell::import_legacy_preferences)),
                load_more: Box::new(forward_unit(weak, Shell::load_more)),
                sign_in: Box::new(forward_unit(weak, Shell::sign_in)),
                switch_account: Box::new(forward(weak, Shell::switch_account)),
                sign_out: Box::new(forward_unit(weak, Shell::sign_out)),
                remove_account: Box::new(forward(weak, Shell::remove_account)),
                select_library_section: Box::new(forward(weak, Shell::select_library_section)),
                create_playlist: Box::new(forward_unit(weak, Shell::create_playlist)),
                manage_playlist: Box::new(forward(weak, Shell::manage_playlist)),
                save_playlist: Box::new({
                    let weak = weak.clone();
                    move |id, saved| {
                        if let Some(shell) = weak.upgrade() {
                            shell.save_playlist(id, saved);
                        }
                    }
                }),
                like_track: Box::new(forward(weak, Shell::like_track)),
                unlike_track: Box::new(forward(weak, Shell::unlike_track)),
                subscribe_artist: Box::new({
                    let weak = weak.clone();
                    move |id, subscribed| {
                        if let Some(shell) = weak.upgrade() {
                            shell.subscribe_artist(id, subscribed);
                        }
                    }
                }),
                add_to_playlist: Box::new(forward(weak, Shell::add_to_playlist)),
                can_edit_library: Box::new({
                    let weak = weak.clone();
                    move || {
                        weak.upgrade()
                            .is_some_and(|shell| shell.facts.borrow().active_account_id.is_some())
                    }
                }),
                is_refused: Box::new({
                    let weak = weak.clone();
                    move |video_id| {
                        weak.upgrade().is_some_and(|shell| {
                            shell.player.borrow().refused_video_ids.contains(video_id)
                        })
                    }
                }),
                queue_track: Box::new({
                    let weak = weak.clone();
                    move |track, next| {
                        if let Some(shell) = weak.upgrade() {
                            shell.enqueue(track, next);
                        }
                    }
                }),
                submit_search: Box::new(forward(weak, Shell::submit_search)),
                clear_recent_searches: Box::new(forward_unit(weak, Shell::clear_recent_searches)),
                check_for_updates: Box::new({
                    let weak = weak.clone();
                    move || {
                        if let Some(shell) = weak.upgrade() {
                            shell.check_for_updates(true);
                        }
                    }
                }),
                reinstall_latest: Box::new(forward_unit(weak, Shell::reinstall_latest)),
                open_url: Box::new(forward(weak, Shell::open_url)),
                sort_tracks: Box::new(forward(weak, Shell::sort_tracks)),
                set_update_channel: Box::new(forward(weak, Shell::set_update_channel)),
                toggle_pause: Box::new(forward_unit(weak, Shell::toggle_pause)),
                artwork: artwork.clone(),
            });
            let (scroller, rows) = ui::page_list(actions.clone());
            let search_bar = ui::search_bar(
                forward(weak, Shell::submit_search),
                forward(weak, Shell::select_filter),
                &glass,
            );
            let (find_bar, find_entry) = ui::find_bar(
                forward(weak, Shell::set_track_find),
                forward_unit(weak, Shell::close_find_bar),
                &glass,
            );
            let sidebar = ui::sidebar(ui::SidebarActions {
                navigate: Box::new(forward(weak, Shell::navigate)),
                select_library: Box::new(forward(weak, Shell::select_library_section)),
                open_entity: Box::new(forward(weak, Shell::open)),
                sign_in: Box::new(forward_unit(weak, Shell::sign_in)),
                switch_account: Box::new(forward(weak, Shell::switch_account)),
                sign_out: Box::new(forward_unit(weak, Shell::sign_out)),
                open_pin: Box::new(forward(weak, Shell::open_pin)),
                move_pin: Box::new({
                    let weak = weak.clone();
                    move |index, offset| {
                        if let Some(shell) = weak.upgrade() {
                            shell.move_pin(index, offset);
                        }
                    }
                }),
                unpin: Box::new(forward(weak, Shell::unpin)),
                edit_sidebar: Box::new(forward_unit(weak, Shell::edit_sidebar)),
                items: actions.clone(),
                artwork: artwork.clone(),
            });
            let official = OfficialHost::new(official_host::Handlers {
                on_event: Box::new(forward(weak, Shell::receive_official)),
                on_status: Box::new(forward(weak, Shell::host_status)),
                on_page_advanced: Box::new(forward(weak, Shell::official_moved_on)),
                on_page_swapped: Box::new(forward(weak, Shell::official_swapped_early)),
                on_diagnostics: Box::new(forward(weak, Shell::host_diagnostics)),
                on_renderer_lost: Box::new(forward(weak, Shell::official_renderer_lost)),
            });
            let personal = PersonalHost::new();
            let mpris = Mpris::start(MprisHandlers {
                snapshot: Box::new({
                    let weak = weak.clone();
                    move || match weak.upgrade() {
                        Some(shell) => shell.player.borrow().snapshot(),
                        None => Player::new().snapshot(),
                    }
                }),
                play: Box::new(forward_unit(weak, Shell::system_play)),
                pause: Box::new(forward_unit(weak, Shell::system_pause)),
                next: Box::new(forward_unit(weak, Shell::next)),
                previous: Box::new(forward_unit(weak, Shell::previous)),
                stop: Box::new(forward_unit(weak, Shell::release_playback)),
                seek: Box::new(forward(weak, Shell::seek)),
                set_volume: Box::new(forward(weak, Shell::set_volume)),
                raise: Box::new(forward_unit(weak, Shell::raise)),
                quit: Box::new(forward_unit(weak, Shell::quit)),
            });
            let bar_actions = Rc::new(BarActions {
                open_link: Box::new(forward(weak, Shell::open_player_link)),
                toggle_pause: Box::new(forward_unit(weak, Shell::toggle_pause)),
                previous: Box::new(forward_unit(weak, Shell::previous)),
                next: Box::new(forward_unit(weak, Shell::next)),
                seek: Box::new(forward(weak, Shell::seek)),
                volume: Box::new(forward(weak, Shell::set_volume)),
                mute: Box::new(forward_unit(weak, Shell::toggle_muted)),
                shuffle: Box::new(forward_unit(weak, Shell::toggle_shuffle)),
                repeat: Box::new(forward_unit(weak, Shell::cycle_repeat)),
                autoplay: Box::new(forward_unit(weak, Shell::toggle_autoplay)),
                radio: Box::new(forward_unit(weak, Shell::start_radio)),
                stop: Box::new(forward_unit(weak, Shell::release_playback)),
                lyrics: Box::new(forward_unit(weak, Shell::toggle_lyrics)),
                queue: Box::new(forward_unit(weak, Shell::toggle_queue)),
                expand: Box::new(forward_unit(weak, Shell::toggle_full_player)),
                mini_player: Box::new(forward_unit(weak, Shell::open_mini_player)),
                import_lyrics: Box::new(forward_unit(weak, Shell::import_timed_lyrics)),
                like_current: Box::new(forward_unit(weak, Shell::like_current_track)),
                sleep: Box::new(forward(weak, Shell::set_sleep_timer)),
            });
            let bar = PlayerBar::new(bar_actions.clone(), artwork.clone());
            let full_player = FullPlayer::new(
                bar_actions.clone(),
                artwork.clone(),
                forward_unit(weak, Shell::close_full_player),
                forward_unit(weak, Shell::toggle_fullscreen),
            );
            // The mini player keeps its own lyrics and queue, because a widget lives in one window.
            let mini_player = MiniPlayer::new(
                app,
                bar_actions,
                artwork.clone(),
                LyricsPanel::new(forward(weak, Shell::seek)),
                QueuePanel::new(
                    forward(weak, Shell::play_queued),
                    forward(weak, Shell::edit_queue),
                    artwork.clone(),
                ),
                forward_unit(weak, Shell::show_in_goosic),
                forward_unit(weak, Shell::mini_pane_changed),
            );
            let backdrop = ArtworkBackdrop::new(artwork.clone());
            {
                let glass = glass.clone();
                backdrop.set_on_update(move || glass.invalidate());
            }
            let queue_panel = QueuePanel::new(
                forward(weak, Shell::play_queued),
                forward(weak, Shell::edit_queue),
                artwork.clone(),
            );
            let lyrics_panel = LyricsPanel::new(forward(weak, Shell::seek));
            let panel_switch = PanelSwitch::new(
                forward_unit(weak, Shell::show_lyrics),
                forward_unit(weak, Shell::show_queue),
            );

            let client = match launched {
                Ok(client) => Some(client),
                Err(error) => {
                    diag!("goosic: {error}");
                    sidebar.connection.set_label("Offline");
                    sidebar
                        .status
                        .set_label(&service_unavailable(&error.to_string()));
                    None
                }
            };

            let panels = gtk::Box::new(gtk::Orientation::Vertical, 0);
            panels.append(&panel_switch.root);
            panels.append(&queue_panel.root);
            panels.append(&lyrics_panel.root);
            let side = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            side.set_hexpand(true);
            side.set_vexpand(true);
            side.add_css_class("goosic-side-panel");
            side.append(&panels);

            let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
            main.set_hexpand(true);
            main.set_vexpand(true);
            main.set_margin_start(212);
            main.set_margin_end(0);
            main.set_margin_top(0);
            main.append(&scroller);
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.set_hexpand(true);
            content.set_vexpand(true);
            content.append(&main);

            // Base scene holds ONLY backdrop + scrolling page content (no hidden WebKit views),
            // so every frosted `GlassFrame` sibling blurs the live artwork and scrolled rows cleanly.
            let base_scene = gtk::Overlay::new();
            base_scene.set_child(Some(&backdrop.widget));
            base_scene.add_overlay(&content);
            let underlay_widget: gtk::Widget = base_scene.clone().upcast();
            let page_toolbar = PageToolbar::new(
                actions.clone(),
                &glass,
                &underlay_widget,
                forward_unit(weak, Shell::open_find_bar),
            );

            let sidebar_glass =
                glass.wrap(&sidebar.root, GlassKind::Sidebar, Some(&underlay_widget));
            sidebar_glass.set_halign(gtk::Align::Start);
            sidebar_glass.set_valign(gtk::Align::Fill);
            sidebar.root.add_css_class("goosic-sidebar");

            let side_glass = glass.wrap(&side, GlassKind::SidePanel, Some(&underlay_widget));
            side_glass.set_width_request(320);
            side_glass.set_halign(gtk::Align::End);
            side_glass.set_valign(gtk::Align::Fill);
            side_glass.set_visible(false);

            bar.root.add_css_class("goosic-player-pill");
            let bar_glass = glass.wrap(&bar.root, GlassKind::PlayerPill, Some(&underlay_widget));
            bar_glass.set_halign(gtk::Align::Fill);
            bar_glass.set_valign(gtk::Align::End);
            bar_glass.set_margin_start(232);
            bar_glass.set_margin_end(20);
            bar_glass.set_margin_bottom(14);

            let sidebar_toggle = gtk::Button::builder()
                .icon_name("sidebar-show-symbolic")
                .tooltip_text("Toggle sidebar")
                .width_request(34)
                .height_request(34)
                .build();
            sidebar_toggle.add_css_class("goosic-sidebar-toggle");
            sidebar_toggle.connect_clicked({
                let toggle = forward_unit(weak, Shell::toggle_sidebar);
                move |_| toggle()
            });
            let sidebar_toggle_glass = glass.wrap(
                &sidebar_toggle,
                GlassKind::SearchPill,
                Some(&underlay_widget),
            );
            sidebar_toggle_glass.set_halign(gtk::Align::Start);
            sidebar_toggle_glass.set_valign(gtk::Align::Start);
            sidebar_toggle_glass.set_margin_start(14);
            sidebar_toggle_glass.set_margin_top(14);

            search_bar.set_valign(gtk::Align::Start);
            search_bar.add_css_class("goosic-search-chrome");
            // Bind search pill, segmented bar, and find bar to `base_scene`.
            glass.set_underlay_all(&underlay_widget);
            // Menus are popovers of their own; they read the same scene for their glass.
            crate::glass::set_window_scene(&underlay_widget);

            {
                let glass = glass.clone();
                scroller.vadjustment().connect_value_changed(move |_| {
                    glass.invalidate();
                });
            }

            let root = gtk::Overlay::new();
            root.set_child(Some(&base_scene));
            root.add_overlay(official.widget());
            root.add_overlay(personal.widget());
            root.add_overlay(&search_bar);
            root.add_overlay(&find_bar);
            root.add_overlay(&page_toolbar.back);
            root.add_overlay(&page_toolbar.trailing);
            root.add_overlay(&sidebar_glass);
            root.add_overlay(&side_glass);
            root.add_overlay(&bar_glass);
            root.add_overlay(&sidebar_toggle_glass);
            root.add_overlay(&full_player.root);

            let window = gtk::ApplicationWindow::builder()
                .application(app)
                .title("Goosic")
                .default_width(1180)
                .default_height(780)
                .child(&root)
                .build();
            window.set_size_request(layout::MIN_WIDTH, 560);
            window.add_css_class("goosic-shell");
            theme::apply_window(&window, Theme::System);
            let background = Background::start(app, &window);
            let system_sleep = SystemSleep::watch({
                let weak = weak.clone();
                move |entering| {
                    if let Some(shell) = weak.upgrade() {
                        if entering {
                            shell.pause_for_system_sleep();
                        } else {
                            shell.system_woke();
                        }
                    }
                }
            });
            let status_icon = StatusIcon::start(TrayHandlers {
                snapshot: Box::new({
                    let weak = weak.clone();
                    move || match weak.upgrade() {
                        Some(shell) => shell.player.borrow().snapshot(),
                        None => Player::new().snapshot(),
                    }
                }),
                show: Box::new(forward_unit(weak, Shell::raise)),
                toggle_pause: Box::new(forward_unit(weak, Shell::toggle_pause)),
                next: Box::new(forward_unit(weak, Shell::next)),
                previous: Box::new(forward_unit(weak, Shell::previous)),
                quit: Box::new(forward_unit(weak, Shell::quit)),
            });

            let facts = ShellFacts {
                discord_status: initial_discord,
                now_playing_notifications: initial_now_playing,
                launch_at_login: crate::autostart::state(),
                ..ShellFacts::default()
            };

            Shell {
                window,
                client,
                browser: RefCell::new(Browser::new()),
                player: RefCell::new(Player::new()),
                lyrics: RefCell::new(Lyrics::new()),
                facts: RefCell::new(facts),
                queue_visible: Cell::new(false),
                full_open: Cell::new(false),
                sidebar_open: Cell::new(true),
                sidebar_docked: Cell::new(None),
                layout_size: Cell::new((1180, 780)),
                main,
                content,
                glass,
                sidebar,
                sidebar_glass,
                sidebar_toggle_glass,
                page_toolbar,
                backdrop,
                full_player,
                mini_player,
                discord,
                now_playing,
                sidebar_prefs: RefCell::new(SidebarPrefs::load()),
                pending_play: RefCell::new(None),
                me: weak.clone(),
                notice_serial: Cell::new(0),
                official,
                personal,
                saved_pages: PageCache::new(),
                mpris,
                background,
                _system_sleep: system_sleep,
                status_icon,
                login: RefCell::new(None),
                account_epoch: Cell::new(0),
                catalog_epoch: Cell::new(0),
                accounts_read: Cell::new(false),
                saved_queue_version: Cell::new(None),
                rows,
                scroller,
                search_bar,
                find_bar,
                find_entry,
                bar,
                bar_glass,
                side,
                side_glass,
                queue_panel,
                lyrics_panel,
                panel_switch,
                diagnostics: RefCell::new(String::new()),
                pending_preferences: RefCell::new(None),
                preference_token: Cell::new(0),
                theme_subscription: RefCell::new(None),
                sleep_deadline: Cell::new(None),
                sleep_end_track: RefCell::new(None),
                clocks: RefCell::default(),
            }
        });
        let weak = Rc::downgrade(&shell);
        *shell.theme_subscription.borrow_mut() = theme::watch_system(move || {
            if let Some(shell) = weak.upgrade() {
                // The desktop changed, or its first answer came in: GTK's menus, the window and
                // the glass all move together.
                shell.apply_theme();
                shell.refresh_player();
            }
        });
        shell.sidebar.apply_prefs(&shell.sidebar_prefs.borrow());
        shell.wire_keyboard();
        shell.wire_window_menu();
        shell.wire_layout();
        shell.render();
        shell.refresh_player();
        shell.connect();
        if shell.client.is_some() {
            let weak = Rc::downgrade(&shell);
            glib::timeout_add_seconds_local_once(4, move || {
                if let Some(shell) = weak.upgrade() {
                    shell.check_for_updates(false);
                }
            });
        }
        shell
    }

    /// What the official page last reported about itself, for when playback does not start.
    pub fn page_diagnostics(&self) -> String {
        self.diagnostics.borrow().clone()
    }

    // MARK: service

    /// Sends a command and hands its answer to `done` on the main loop. A failure that means the
    /// channel is gone is also shown as the service going offline.
    fn send(
        self: &Rc<Self>,
        command: &str,
        payload: RequestPayload,
        done: impl FnOnce(&Rc<Shell>, Answer) + 'static,
    ) {
        let Some(client) = &self.client else {
            done(
                self,
                Err(TransportError::Unavailable(
                    "goosic-service is not running".to_owned(),
                )),
            );
            return;
        };
        let answer = bridge::request(client, command, payload);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = answer.await;
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if let Err(error) = &result {
                if error.invalidates_connection() {
                    shell.facts.borrow_mut().connected = false;
                    shell.sidebar.connection.set_label("Offline");
                    shell
                        .sidebar
                        .status
                        .set_label(&service_unavailable(&error.to_string()));
                }
            }
            done(&shell, result);
        });
    }

    /// The first exchange is `hello`, before anything else is asked, so a service that is missing
    /// or speaks another protocol version fails while the sidebar still says "Connecting".
    fn connect(self: &Rc<Self>) {
        if self.client.is_none() {
            return;
        }
        self.send("hello", RequestPayload::default(), |shell, answer| {
            shell.show_connection(answer)
        });
    }

    fn show_connection(self: &Rc<Self>, answer: Answer) {
        match answer {
            Ok(response) => {
                self.apply_lease(&response);
                let message = response
                    .payload
                    .and_then(|payload| payload.message)
                    .unwrap_or_else(|| "goosic-service ready".to_owned());
                diag!("goosic: connected — {message}");
                self.facts.borrow_mut().connected = true;
                self.sidebar.connection.set_label("Browsing as a guest");
                self.sidebar.status.set_label("");
                self.sidebar.status.set_visible(false);
                self.load_preferences();
                self.load_accounts();
            }
            Err(error) => {
                let (code, message) = error.describe();
                diag!("goosic: could not connect ({code}): {message}");
                self.sidebar.connection.set_label("Offline");
                self.sidebar
                    .status
                    .set_label(&service_unavailable(&message));
            }
        }
    }

    /// Reads stored preferences and applies them before the first page loads, so the app opens
    /// where it was left rather than snapping there a moment later.
    fn load_preferences(self: &Rc<Self>) {
        self.send(
            "settings.get",
            RequestPayload::default(),
            |shell, answer| {
                let settings = answer
                    .ok()
                    .and_then(|response| response.payload)
                    .and_then(|payload| payload.settings);
                if let Some(settings) = settings {
                    shell.adopt_settings(&settings);
                    let route = match settings.start_page.as_str() {
                        "library" | "liked" => Route::Library,
                        "last" => Route::from_raw(&settings.last_route).unwrap_or(Route::Home),
                        _ => Route::Home,
                    };
                    {
                        let mut browser = shell.browser.borrow_mut();
                        browser.navigate(route);
                        if settings.start_page == "liked" {
                            browser.select_library_section(LibrarySection::Songs);
                        }
                    }
                    ui::select_route(&shell.sidebar.routes, route);
                }
                shell.refresh_player();
                shell.show_new_page();
            },
        );
    }

    /// Takes on stored preferences, whether read at launch or imported from the previous Goosic.
    /// Where the app opens is left to the caller: an import must not move the user.
    fn adopt_settings(&self, settings: &SettingsSnapshot) {
        self.player.borrow_mut().apply_settings(settings);
        let theme = Theme::named(&settings.theme);
        {
            let mut facts = self.facts.borrow_mut();
            facts.theme = theme;
            facts.legacy_imported = settings.imported_from_legacy;
            facts.legacy_available = settings.legacy_available;
            facts.hide_explicit = settings.hide_explicit;
            facts.start_page = settings.start_page.clone();
            facts.update_channel = UpdateChannel::parse(&settings.update_channel);
            facts.reduce_motion = settings.reduce_motion;
            facts.artwork_background = settings.artwork_background;
            facts.autoplay = settings.autoplay;
            facts.shuffle = settings.shuffle;
        }
        if let Some(gtk_settings) = gtk::Settings::default() {
            gtk_settings.set_gtk_enable_animations(!settings.reduce_motion);
        }
        self.apply_theme();
        self.queue_visible.set(settings.queue_visible);
        self.sync_side_panels();
    }

    /// Applies the chosen appearance to GTK, the window, its open dialogs and the glass.
    fn apply_theme(&self) {
        let theme = self.facts.borrow().theme;
        theme::apply(theme);
        theme::apply_window(&self.window, theme);
        for window in gtk::Window::list_toplevels() {
            let Ok(window) = window.downcast::<gtk::Window>() else {
                continue;
            };
            if window.transient_for().as_ref() == Some(self.window.upcast_ref()) {
                theme::match_window(&window, &self.window);
            }
        }
        self.sync_appearance();
    }

    fn sync_appearance(&self) {
        let light = self.window.has_css_class("goosic-light");
        let high_contrast = self.window.has_css_class("goosic-high-contrast");
        let reduce_motion = self.facts.borrow().reduce_motion;
        self.backdrop.set_appearance(light, self.full_open.get());
        self.glass.set_appearance(light, high_contrast);
        self.full_player
            .set_appearance(reduce_motion, high_contrast);
        self.mini_player
            .set_appearance(reduce_motion, high_contrast);
        self.lyrics_panel
            .set_appearance(light, high_contrast, reduce_motion);
    }

    /// Queues a preference change, coalescing rapid ones such as a volume drag into one save.
    fn save_preferences(self: &Rc<Self>, patch: PreferencesPatch) {
        let merged = merge_preferences(self.pending_preferences.borrow_mut().take(), patch);
        *self.pending_preferences.borrow_mut() = Some(merged);
        let token = self.preference_token.get() + 1;
        self.preference_token.set(token);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(PREFERENCE_SAVE_DELAY, move || {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if shell.preference_token.get() != token {
                return;
            }
            let Some(patch) = shell.pending_preferences.borrow_mut().take() else {
                return;
            };
            let payload = RequestPayload {
                preferences: Some(patch),
                ..Default::default()
            };
            shell.send("settings.set", payload, |_, _| {});
        });
    }

    pub fn set_theme(self: &Rc<Self>, theme: Theme) {
        self.facts.borrow_mut().theme = theme;
        self.apply_theme();
        // Redrawn once the current signal has returned: the choice may come from the settings
        // page's own toggle, and rebuilding the page inside that toggle's signal would destroy it
        // mid-emission.
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(shell) = weak.upgrade() {
                shell.render();
            }
        });
        self.save_preferences(PreferencesPatch {
            theme: Some(theme.raw_value().to_owned()),
            ..Default::default()
        });
    }

    fn set_hide_explicit(self: &Rc<Self>, enabled: bool) {
        self.facts.borrow_mut().hide_explicit = enabled;
        self.save_preferences(PreferencesPatch {
            hide_explicit: Some(enabled),
            ..Default::default()
        });
        self.render_soon();
    }

    fn set_start_page(self: &Rc<Self>, page: String) {
        self.facts.borrow_mut().start_page = page.clone();
        self.save_preferences(PreferencesPatch {
            start_page: Some(page),
            ..Default::default()
        });
        self.render_soon();
    }

    fn set_artwork_background(self: &Rc<Self>, enabled: bool) {
        self.facts.borrow_mut().artwork_background = enabled;
        self.save_preferences(PreferencesPatch {
            artwork_background: Some(enabled),
            ..Default::default()
        });
        self.refresh_player();
        self.render_soon();
    }

    fn set_reduce_motion(self: &Rc<Self>, enabled: bool) {
        self.facts.borrow_mut().reduce_motion = enabled;
        if let Some(gtk_settings) = gtk::Settings::default() {
            gtk_settings.set_gtk_enable_animations(!enabled);
        }
        self.sync_appearance();
        self.save_preferences(PreferencesPatch {
            reduce_motion: Some(enabled),
            ..Default::default()
        });
        self.render_soon();
    }

    fn set_discord_status(self: &Rc<Self>, enabled: bool) {
        self.facts.borrow_mut().discord_status = enabled;
        self.discord.set_enabled(enabled);
        self.refresh_player();
        self.render_soon();
    }

    /// Switches between tested releases and pre-releases too. Switching back to stable never
    /// downgrades: this copy stays as it is until a stable release passes it.
    fn set_update_channel(self: &Rc<Self>, channel: UpdateChannel) {
        if self.facts.borrow().update_channel == channel {
            return;
        }
        {
            let mut facts = self.facts.borrow_mut();
            facts.update_channel = channel;
            if !matches!(facts.update_status, crate::updater::UpdateStatus::Checking) {
                facts.update_status = crate::updater::UpdateStatus::Idle;
            }
        }
        self.save_preferences(PreferencesPatch {
            update_channel: Some(
                match channel {
                    UpdateChannel::Stable => "stable",
                    UpdateChannel::Experimental => "experimental",
                }
                .to_owned(),
            ),
            ..Default::default()
        });
        self.render_soon();
    }

    fn set_now_playing_notifications(self: &Rc<Self>, enabled: bool) {
        self.facts.borrow_mut().now_playing_notifications = enabled;
        self.now_playing
            .set_enabled(self.window.application().as_ref(), enabled);
        self.render_soon();
    }

    fn set_launch_at_login(self: &Rc<Self>, enabled: bool) {
        let result = crate::autostart::set_enabled(enabled);
        {
            let mut facts = self.facts.borrow_mut();
            facts.launch_at_login = crate::autostart::state();
            facts.launch_at_login_error = result.err();
        }
        self.render_soon();
    }

    /// Saves a change to the sidebar, then redraws it and any page that offers Pin or Unpin.
    fn change_sidebar(self: &Rc<Self>, change: impl FnOnce(&mut SidebarPrefs)) {
        let prefs = {
            let mut prefs = self.sidebar_prefs.borrow_mut();
            change(&mut prefs);
            prefs.save();
            prefs.clone()
        };
        self.sidebar.apply_prefs(&prefs);
        self.render_soon();
    }

    fn toggle_pin(self: &Rc<Self>, pin: Pin) {
        if self.sidebar_prefs.borrow().is_pinned(&pin.kind, &pin.id) {
            self.change_sidebar(|prefs| prefs.unpin(&pin.kind, &pin.id));
            return;
        }
        if self.sidebar_prefs.borrow().pins.len() >= crate::sidebar_prefs::MAXIMUM_PINS {
            self.notify(&format!(
                "You can pin up to {} items. Unpin one to make room.",
                crate::sidebar_prefs::MAXIMUM_PINS
            ));
            return;
        }
        self.change_sidebar(|prefs| {
            prefs.pin(pin);
        });
    }

    fn unpin(self: &Rc<Self>, pin: Pin) {
        self.change_sidebar(|prefs| prefs.unpin(&pin.kind, &pin.id));
    }

    fn move_pin(self: &Rc<Self>, index: usize, offset: isize) {
        self.change_sidebar(|prefs| prefs.move_pin(index, offset));
    }

    fn open_pin(self: &Rc<Self>, pin: Pin) {
        match pin.entity() {
            Some(entity) => self.open(entity),
            None => {
                let track = pin.track();
                let context: Rc<[Track]> = Rc::from(vec![track.clone()]);
                self.play(track, context);
            }
        }
    }

    fn edit_sidebar(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let window = ui::edit_sidebar_window(
            self.window.upcast_ref(),
            ui::EditSidebarActions {
                current: Box::new({
                    let weak = weak.clone();
                    move || {
                        weak.upgrade()
                            .map(|shell| shell.sidebar_prefs.borrow().clone())
                            .unwrap_or_default()
                    }
                }),
                set_shown: Box::new({
                    let weak = weak.clone();
                    move |tag, shown| {
                        if let Some(shell) = weak.upgrade() {
                            shell.change_sidebar(|prefs| prefs.set_shown(tag, shown));
                        }
                    }
                }),
                move_pin: Box::new({
                    let weak = weak.clone();
                    move |index, offset| {
                        if let Some(shell) = weak.upgrade() {
                            shell.move_pin(index, offset);
                        }
                    }
                }),
                unpin: Box::new(forward(&weak, Shell::unpin)),
            },
        );
        window.present();
    }

    fn set_debug_mode(self: &Rc<Self>, enabled: bool) {
        crate::diagnostics::set_enabled(enabled);
        self.facts.borrow_mut().debug_mode = enabled;
        self.refresh_player();
        self.render_soon();
    }

    fn check_for_updates(self: &Rc<Self>, user_initiated: bool) {
        if matches!(
            self.facts.borrow().update_status,
            crate::updater::UpdateStatus::Checking
        ) {
            return;
        }
        if user_initiated {
            self.facts.borrow_mut().update_status = crate::updater::UpdateStatus::Checking;
            self.render_soon();
        }
        let weak = Rc::downgrade(self);
        let channel = self.facts.borrow().update_channel;
        crate::updater::check(channel, Wanted::Newer, move |status| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if !user_initiated && matches!(status, crate::updater::UpdateStatus::Failed(_)) {
                return;
            }
            if let crate::updater::UpdateStatus::Available { ref version, .. } = status {
                shell.notify(&format!(
                    "Goosic {version} is available. Update in Settings."
                ));
            }
            shell.facts.borrow_mut().update_status = status;
            shell.render_soon();
        });
    }

    /// Opens the newest release's download even when this copy already reports that version, for a
    /// copy that is damaged or wrong about itself.
    fn reinstall_latest(self: &Rc<Self>) {
        use crate::updater::UpdateStatus;
        if matches!(self.facts.borrow().update_status, UpdateStatus::Checking) {
            return;
        }
        self.facts.borrow_mut().update_status = UpdateStatus::Checking;
        self.render_soon();
        let weak = Rc::downgrade(self);
        let channel = self.facts.borrow().update_channel;
        crate::updater::check(channel, Wanted::Reinstall, move |status| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            let next = match status {
                UpdateStatus::Available {
                    version,
                    download_url,
                    ..
                } => {
                    shell.notify(&format!(
                        "Opening the Goosic {version} download. Install it over this copy."
                    ));
                    shell.open_url(download_url);
                    UpdateStatus::Idle
                }
                UpdateStatus::Failed(reason) => UpdateStatus::Failed(reason),
                _ => {
                    shell.notify(
                        "This copy is newer than the latest release on your update channel.",
                    );
                    UpdateStatus::Idle
                }
            };
            shell.facts.borrow_mut().update_status = next;
            shell.render_soon();
        });
    }

    fn open_url(self: &Rc<Self>, url: String) {
        if !url.starts_with("https://") {
            return;
        }
        gtk::UriLauncher::new(&url).launch(Some(&self.window), None::<&gio::Cancellable>, |_| {});
    }

    fn clear_recent_searches(self: &Rc<Self>) {
        self.browser.borrow_mut().clear_recent_searches();
        self.render();
    }

    fn sort_tracks(self: &Rc<Self>, order: crate::pages::TrackSort) {
        self.browser.borrow_mut().set_track_sort(order);
        self.render();
    }

    fn set_track_find(self: &Rc<Self>, text: String) {
        self.browser.borrow_mut().set_track_find(&text);
        self.render();
    }

    pub(super) fn open_find_bar(self: &Rc<Self>) {
        if !self.browser.borrow().can_find_tracks() {
            return self.search_focus();
        }
        self.find_bar.set_visible(true);
        self.find_entry.grab_focus();
        self.apply_layout();
    }

    pub(super) fn close_find_bar(self: &Rc<Self>) {
        if !self.find_bar.is_visible() {
            return;
        }
        self.find_bar.set_visible(false);
        self.find_entry.set_text("");
        self.browser.borrow_mut().set_track_find("");
        self.render();
    }

    pub(super) fn open_mini_player(self: &Rc<Self>) {
        // Shown first, so the refresh below counts it as visible and fills it in.
        self.mini_player.present();
        self.refresh_player();
    }

    /// The mini player's Show in Goosic: back to the main window, on the full player.
    fn show_in_goosic(self: &Rc<Self>) {
        self.raise();
        if !self.full_open.get() {
            self.toggle_full_player();
        }
    }

    /// The mini player opened, swapped or closed its pane, or was shown or hidden.
    fn mini_pane_changed(self: &Rc<Self>) {
        let wanted = self.mini_player.visible_pane() == Some(MiniPane::Lyrics);
        let started = {
            let mut lyrics = self.lyrics.borrow_mut();
            let started = wanted && !lyrics.shown_in_mini;
            lyrics.shown_in_mini = wanted;
            started
        };
        if started {
            self.load_lyrics();
        }
        self.refresh_panels();
    }

    /// Opens a native file picker (XDG FileChooser portal in Flatpak) to load session-only
    /// timed-lyrics JSON for the currently playing track without touching playback authority.
    pub(super) fn import_timed_lyrics(self: &Rc<Self>) {
        let Some(video_id) = self
            .player
            .borrow()
            .current
            .as_ref()
            .map(|t| t.video_id.clone())
        else {
            return self.notify("Play a song to import its lyrics.");
        };
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Goosic Timed Lyrics (*.json)"));
        filter.add_pattern("*.json");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Import Timed Lyrics")
            .filters(&filters)
            .build();
        let weak = Rc::downgrade(self);
        dialog.open(
            Some(&self.window),
            None::<&gio::Cancellable>,
            move |result| {
                let Some(shell) = weak.upgrade() else {
                    return;
                };
                let Ok(file) = result else {
                    return;
                };
                let label = file
                    .basename()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| "local file".to_owned());
                match file.load_contents(None::<&gio::Cancellable>) {
                    Ok((bytes, _)) => match decode_imported_lyrics(&bytes) {
                        Ok(document) => {
                            let still_same = shell
                                .player
                                .borrow()
                                .current
                                .as_ref()
                                .is_some_and(|t| t.video_id == video_id);
                            if !still_same {
                                return;
                            }
                            {
                                let mut lyrics = shell.lyrics.borrow_mut();
                                lyrics.visible = true;
                                lyrics.install_imported(&video_id, document, &label);
                            }
                            shell.queue_visible.set(false);
                            shell.sync_side_panels();
                            shell.notify("Lyrics imported.");
                        }
                        Err(reason) => shell.notify(&reason),
                    },
                    Err(error) => {
                        shell.fail("Couldn't read that lyrics file", &error.to_string());
                    }
                }
            },
        );
    }

    fn subscribe_artist(self: &Rc<Self>, artist_id: String, subscribed: bool) {
        if self.facts.borrow().active_account_id.is_none() {
            return;
        }
        let op = if subscribed {
            "subscribeArtist"
        } else {
            "unsubscribeArtist"
        };
        let msg = if subscribed {
            "Following."
        } else {
            "Unfollowed."
        };
        self.mutate_library(op, json!({"channelId": artist_id}), msg);
    }

    fn start_radio_for(self: &Rc<Self>, track: Track) {
        let command = Command::StartRadio {
            track: queue_track(&track),
        };
        self.move_queue(command, std::slice::from_ref(&track));
    }

    /// Whether the lyric sweep has anything to animate: lyrics on screen, with a document, while a
    /// song is heard. Paused, hidden or between songs, nothing on screen moves.
    fn lyrics_clock_wanted(&self) -> bool {
        let lyrics = self.lyrics.borrow();
        if !lyrics.wanted() || lyrics.document().is_none() {
            return false;
        }
        let player = self.player.borrow();
        player.confirmed
            && !player.paused
            && !player.advertisement
            && (self.full_open.get() || self.side_glass.is_visible() || lyrics.shown_in_mini)
    }

    /// Starts the clocks that have work and leaves the rest stopped. Called whenever the player,
    /// the panels or the page change, which is every moment one of them could start to matter.
    ///
    /// They used to run from launch to quit: the lyric clock 30 times a second, the countdown
    /// once a second and the queue check every three seconds, about 31 wakeups a second for an
    /// app sitting idle in the background. Each now starts when its work appears and stops
    /// itself when the work is gone.
    fn keep_clocks(&self) {
        let mut clocks = self.clocks.borrow_mut();
        if clocks.lyrics.is_none() && self.lyrics_clock_wanted() {
            let weak = self.me.clone();
            clocks.lyrics = Some(glib::timeout_add_local(
                std::time::Duration::from_millis(33),
                move || {
                    let Some(shell) = weak.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    if !shell.lyrics_clock_wanted() {
                        shell.clocks.borrow_mut().lyrics = None;
                        return glib::ControlFlow::Break;
                    }
                    let lyrics = shell.lyrics.borrow();
                    let pos = shell.player.borrow().interpolated_position(Instant::now());
                    if lyrics.visible {
                        if shell.full_open.get() {
                            shell.full_player.lyrics.update(&lyrics, pos);
                        } else {
                            shell.lyrics_panel.update(&lyrics, pos);
                        }
                    }
                    if lyrics.shown_in_mini {
                        shell.mini_player.lyrics.update(&lyrics, pos);
                    }
                    glib::ControlFlow::Continue
                },
            ));
        }
        if clocks.countdown.is_none() && self.countdown_wanted() {
            let weak = self.me.clone();
            clocks.countdown = Some(glib::timeout_add_seconds_local(1, move || {
                let Some(shell) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                shell.count_down();
                if shell.countdown_wanted() {
                    return glib::ControlFlow::Continue;
                }
                shell.clocks.borrow_mut().countdown = None;
                glib::ControlFlow::Break
            }));
        }
        let unsaved = self
            .saved_queue_version
            .get()
            .is_some_and(|written| written != self.player.borrow().saved_queue_version());
        if clocks.queue_save.is_none() && unsaved {
            let weak = self.me.clone();
            clocks.queue_save = Some(glib::timeout_add_seconds_local_once(3, move || {
                if let Some(shell) = weak.upgrade() {
                    shell.clocks.borrow_mut().queue_save = None;
                    shell.save_queue();
                    // Changed again while it waited, or the write failed: try once more later.
                    shell.keep_clocks();
                }
            }));
        }
    }

    /// Reads the previous Goosic's preferences. The service reads them without changing them and
    /// never carries credentials over.
    fn import_legacy_preferences(self: &Rc<Self>) {
        if !self.facts.borrow().legacy_available {
            return self.notify("No earlier Goosic settings were found.");
        }
        self.set_status("Importing preferences from the previous Goosic…");
        self.send(
            "settings.importLegacy",
            RequestPayload::default(),
            |shell, answer| match answer {
                Ok(response) => {
                    let payload = response.payload.unwrap_or_default();
                    if let Some(settings) = &payload.settings {
                        shell.adopt_settings(settings);
                    }
                    shell.render();
                    shell.notify("Settings imported from the earlier Goosic.");
                }
                Err(error) => {
                    let (_, message) = error.describe();
                    shell.fail("Couldn't import your earlier settings", &message);
                }
            },
        );
    }

    // MARK: navigation

    pub fn navigate(self: &Rc<Self>, route: Route) {
        self.dismiss_overlay_sidebar();
        self.browser.borrow_mut().navigate(route);
        // Selecting a row does not activate it, so this cannot come back here.
        ui::select_route(&self.sidebar.routes, route);
        self.show_new_page();
        self.save_preferences(PreferencesPatch {
            last_route: Some(route.raw_value().to_owned()),
            ..Default::default()
        });
    }

    fn open_player_link(self: &Rc<Self>, entity: EntityReference) {
        if self.full_open.get() {
            self.close_full_player();
        }
        self.mini_player.window.set_visible(false);
        self.raise();
        self.open(entity);
    }

    fn open(self: &Rc<Self>, entity: EntityReference) {
        self.browser.borrow_mut().open(entity);
        self.show_new_page();
    }

    /// A card's Play or Shuffle: open the album, playlist or artist and, once its songs are
    /// there, play them. Going somewhere else first calls it off.
    fn play_entity(self: &Rc<Self>, entity: EntityReference, shuffle: bool) {
        let playable = !matches!(entity, EntityReference::Category(_));
        self.browser.borrow_mut().open(entity);
        let pending = self
            .browser
            .borrow()
            .current_key()
            .filter(|_| playable)
            .map(|key| (key, shuffle));
        *self.pending_play.borrow_mut() = pending;
        self.show_new_page();
    }

    /// Starts a waiting Play or Shuffle once the page it is for shows its songs.
    fn start_pending_play(&self, rows: &[crate::pages::PageRow]) {
        let Some((key, shuffle)) = self.pending_play.borrow().clone() else {
            return;
        };
        if self.browser.borrow().current_key().as_ref() != Some(&key) {
            self.pending_play.replace(None);
            return;
        }
        let tracks = rows.iter().find_map(|row| match row {
            crate::pages::PageRow::CollectionHeader { tracks, .. }
            | crate::pages::PageRow::ArtistHero { tracks, .. }
                if !tracks.is_empty() =>
            {
                Some(tracks.clone())
            }
            _ => None,
        });
        let Some(tracks) = tracks else {
            return;
        };
        self.pending_play.replace(None);
        let me = self.me.clone();
        glib::idle_add_local_once(move || {
            if let Some(shell) = me.upgrade() {
                shell.launch(&tracks, None, Some(shuffle));
            }
        });
    }

    fn back(self: &Rc<Self>) {
        self.browser.borrow_mut().back();
        self.show_new_page();
    }

    fn retry(self: &Rc<Self>) {
        self.load_current(true);
    }

    /// Fetches the next part of the page on screen, if it continues and is not fetching it already.
    fn load_more(self: &Rc<Self>) {
        let Some(key) = self.browser.borrow().current_key() else {
            return;
        };
        let request = self.browser.borrow_mut().begin_more(&key);
        let Some((cursor, payload)) = request else {
            return;
        };
        let epoch = self.catalog_epoch.get();
        self.render();
        if let Some((browse_id, title, shape)) = self.personal_source(&key) {
            let weak = Rc::downgrade(self);
            let requested_cursor = cursor.clone();
            self.personal
                .browse(&browse_id, &title, Some(&cursor), shape, move |answer| {
                    let Some(shell) = weak.upgrade() else {
                        return;
                    };
                    if shell.catalog_epoch.get() != epoch {
                        return;
                    }
                    shell.browser.borrow_mut().finish_more_personal(
                        key.clone(),
                        &requested_cursor,
                        answer,
                    );
                    if shell.browser.borrow().current_key().as_ref() == Some(&key) {
                        shell.render();
                    }
                });
            return;
        }
        self.send("catalog.continue", payload, move |shell, answer| {
            if shell.catalog_epoch.get() != epoch {
                return;
            }
            shell
                .browser
                .borrow_mut()
                .finish_more(key.clone(), &cursor, answer);
            let current = shell.browser.borrow().current_key();
            if current.as_ref() == Some(&key) {
                shell.render();
            }
        });
    }

    fn submit_search(self: &Rc<Self>, text: String) {
        self.browser.borrow_mut().submit_search(&text);
        self.show_new_page();
    }

    fn select_filter(self: &Rc<Self>, filter: SearchFilter) {
        let changed = self.browser.borrow_mut().select_filter(filter);
        if changed {
            self.show_new_page();
        }
    }

    fn select_library_section(self: &Rc<Self>, section: LibrarySection) {
        ui::select_library_section(&self.sidebar.routes, section);
        if self.browser.borrow_mut().select_library_section(section) {
            self.show_new_page();
        }
    }

    fn create_playlist(self: &Rc<Self>) {
        if self.facts.borrow().active_account_id.is_none() {
            return;
        }
        // The Mac's New playlist alert: a name, Cancel and Create.
        let entry = gtk::Entry::builder().placeholder_text("Name").build();
        let (window, buttons) = ui::alert_window(
            &self.window,
            "New playlist",
            Some("The playlist is private until you change it."),
            Some(entry.upcast_ref()),
            &[
                ("Cancel", ui::AlertButton::Plain),
                ("Create", ui::AlertButton::Default),
            ],
        );
        let (cancel, create) = (buttons[0].clone(), buttons[1].clone());
        let dismiss = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = dismiss.upgrade() {
                window.close();
            }
        });
        let weak = Rc::downgrade(self);
        let dismiss = window.downgrade();
        let field = entry.clone();
        create.connect_clicked(move |_| {
            let title = field.text().trim().to_owned();
            if let Some(shell) = weak.upgrade() {
                if title.is_empty() {
                    shell.notify("A playlist needs a name.");
                } else {
                    shell.mutate_library(
                        "createPlaylist",
                        json!({"title": title, "privacy": "PRIVATE"}),
                        "Playlist created.",
                    );
                    if let Some(window) = dismiss.upgrade() {
                        window.close();
                    }
                }
            }
        });
        entry.connect_activate(move |_| create.emit_clicked());
        window.present();
        entry.grab_focus();
    }

    fn like_track(self: &Rc<Self>, video_id: String) {
        self.mutate_library(
            "rateTrack",
            json!({"videoId": video_id, "status": "LIKE"}),
            "Added to Liked Music.",
        );
    }

    fn unlike_track(self: &Rc<Self>, video_id: String) {
        self.mutate_library(
            "rateTrack",
            json!({"videoId": video_id, "status": "INDIFFERENT"}),
            "Removed from Liked Music.",
        );
    }

    fn save_playlist(self: &Rc<Self>, playlist_id: String, saved: bool) {
        self.mutate_library(
            "ratePlaylist",
            json!({"playlistId": playlist_id, "saved": saved}),
            if saved {
                "Added to Library."
            } else {
                "Removed from Library."
            },
        );
    }

    fn manage_playlist(self: &Rc<Self>, playlist_id: String) {
        if self.facts.borrow().active_account_id.is_none() {
            return;
        }
        let weak = Rc::downgrade(self);
        let epoch = self.catalog_epoch.get();
        self.personal
            .mutate("listUserPlaylists", json!({}), move |result| {
                let Some(shell) = weak.upgrade() else {
                    return;
                };
                if shell.catalog_epoch.get() != epoch {
                    return;
                }
                let owned = match result {
                    Ok(value) => value,
                    Err(message) => {
                        shell.set_status(&message);
                        return;
                    }
                };
                let bare = playlist_id.strip_prefix("VL").unwrap_or(&playlist_id);
                let found = owned["value"].as_array().and_then(|playlists| {
                    playlists
                        .iter()
                        .find(|item| item["id"].as_str() == Some(bare))
                });
                let Some(found) = found else {
                    shell.notify("Only your own playlists can be edited.");
                    return;
                };
                let title = found["title"].as_str().unwrap_or("Playlist").to_owned();
                shell.show_playlist_manager(playlist_id, title);
            });
    }

    fn show_playlist_manager(self: &Rc<Self>, playlist_id: String, title: String) {
        // The Mac's playlist editing, in one small window: the name with Rename beside it, who
        // can see it, and Delete apart at the bottom.
        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let name_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = gtk::Entry::builder().text(&title).hexpand(true).build();
        let rename = gtk::Button::with_label("Rename");
        rename.add_css_class("goosic-alert-button");
        name_row.append(&name);
        name_row.append(&rename);
        body.append(&name_row);
        let privacy_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let privacy_label = gtk::Label::new(Some("Visible to:"));
        privacy_label.set_xalign(0.0);
        privacy_label.set_hexpand(true);
        privacy_row.append(&privacy_label);
        let public = gtk::Button::with_label("Everyone");
        let private = gtk::Button::with_label("Only Me");
        for button in [&public, &private] {
            button.add_css_class("goosic-alert-button");
            privacy_row.append(button);
        }
        body.append(&privacy_row);
        let (window, buttons) = ui::alert_window(
            &self.window,
            "Edit Playlist",
            None,
            Some(body.upcast_ref()),
            &[
                ("Delete Playlist…", ui::AlertButton::Destructive),
                ("Done", ui::AlertButton::Default),
            ],
        );
        let (delete, done) = (buttons[0].clone(), buttons[1].clone());
        let dismiss = window.downgrade();
        done.connect_clicked(move |_| {
            if let Some(window) = dismiss.upgrade() {
                window.close();
            }
        });
        let weak = Rc::downgrade(self);
        let id = playlist_id.clone();
        let field = name.clone();
        rename.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                let title = field.text().trim().to_owned();
                if title.is_empty() {
                    shell.notify("A playlist needs a name.");
                } else {
                    shell.mutate_library(
                        "renamePlaylist",
                        json!({"playlistId": id, "title": title}),
                        "Playlist renamed.",
                    );
                }
            }
        });
        {
            let rename = rename.clone();
            name.connect_activate(move |_| rename.emit_clicked());
        }
        for (button, privacy, label) in [
            (&public, "PUBLIC", "Playlist is public."),
            (&private, "PRIVATE", "Playlist is private."),
        ] {
            let weak = Rc::downgrade(self);
            let id = playlist_id.clone();
            button.connect_clicked(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.mutate_library(
                        "setPlaylistPrivacy",
                        json!({"playlistId": id, "privacy": privacy}),
                        label,
                    );
                }
            });
        }
        let weak = Rc::downgrade(self);
        let parent = window.downgrade();
        delete.connect_clicked(move |_| {
            if let (Some(shell), Some(parent)) = (weak.upgrade(), parent.upgrade()) {
                shell.confirm_playlist_deletion(&parent, playlist_id.clone());
            }
        });
        window.present();
    }

    fn confirm_playlist_deletion(self: &Rc<Self>, parent: &gtk::Window, playlist_id: String) {
        // Confirmed rather than undoable: YouTube Music offers no way back, as the Mac says.
        let (window, buttons) = ui::alert_window(
            parent,
            "Delete this playlist?",
            Some("This cannot be undone."),
            None,
            &[
                ("Cancel", ui::AlertButton::Plain),
                ("Delete", ui::AlertButton::Destructive),
            ],
        );
        let (cancel, delete) = (buttons[0].clone(), buttons[1].clone());
        let dismiss = window.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = dismiss.upgrade() {
                window.close();
            }
        });
        let weak = Rc::downgrade(self);
        let dismiss = window.downgrade();
        let manager = parent.downgrade();
        delete.connect_clicked(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.delete_playlist(playlist_id.clone());
            }
            if let Some(window) = dismiss.upgrade() {
                window.close();
            }
            if let Some(window) = manager.upgrade() {
                window.close();
            }
        });
        window.present();
    }

    fn delete_playlist(self: &Rc<Self>, playlist_id: String) {
        let account = self.facts.borrow().active_account_id.clone();
        let weak = Rc::downgrade(self);
        self.personal.mutate(
            "deletePlaylist",
            json!({"playlistId": playlist_id}),
            move |result| {
                let Some(shell) = weak.upgrade() else {
                    return;
                };
                if shell.facts.borrow().active_account_id != account {
                    return;
                }
                match result {
                    Ok(_) => {
                        shell.browser.borrow_mut().clear_account_pages();
                        shell.expire_saved_pages(account.as_deref());
                        shell.navigate(Route::Library);
                        shell.notify("Playlist deleted.");
                    }
                    Err(message) => shell.fail("Couldn't delete the playlist", &message),
                }
            },
        );
    }

    fn add_to_playlist(self: &Rc<Self>, video_id: String) {
        if self.facts.borrow().active_account_id.is_none() {
            return;
        }
        let weak = Rc::downgrade(self);
        let epoch = self.catalog_epoch.get();
        self.personal
            .mutate("listUserPlaylists", json!({}), move |result| {
                let Some(shell) = weak.upgrade() else {
                    return;
                };
                if shell.catalog_epoch.get() != epoch {
                    return;
                }
                let value = match result {
                    Ok(value) => value,
                    Err(message) => {
                        shell.set_status(&message);
                        return;
                    }
                };
                let playlists = value
                    .get("value")
                    .and_then(|value| value.as_array())
                    .cloned()
                    .unwrap_or_default();
                if playlists.is_empty() {
                    shell.notify("Create a playlist first, then add songs to it.");
                    return;
                }
                let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
                list.set_margin_start(20);
                list.set_margin_end(20);
                list.set_margin_top(20);
                list.set_margin_bottom(20);
                let window = gtk::Window::builder()
                    .title("Add to playlist")
                    .transient_for(&shell.window)
                    .modal(true)
                    .default_width(320)
                    .child(&list)
                    .build();
                theme::match_window(&window, &shell.window);
                for playlist in &playlists {
                    if let (Some(id), Some(title)) =
                        (playlist["id"].as_str(), playlist["title"].as_str())
                    {
                        let button = gtk::Button::with_label(title);
                        let weak = Rc::downgrade(&shell);
                        let dismiss = window.downgrade();
                        let playlist_id = id.to_owned();
                        let video_id = video_id.clone();
                        button.connect_clicked(move |_| {
                            if let Some(shell) = weak.upgrade() {
                                shell.mutate_library(
                                    "addToPlaylist",
                                    json!({"playlistId": playlist_id, "videoId": video_id}),
                                    "Added to playlist.",
                                );
                            }
                            if let Some(window) = dismiss.upgrade() {
                                window.close();
                            }
                        });
                        list.append(&button);
                    }
                }
                window.present();
            });
    }

    fn mutate_library(
        self: &Rc<Self>,
        operation: &str,
        args: serde_json::Value,
        success: &'static str,
    ) {
        let account = self.facts.borrow().active_account_id.clone();
        if account.is_none() {
            return;
        }
        let weak = Rc::downgrade(self);
        self.personal.mutate(operation, args, move |result| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if shell.facts.borrow().active_account_id != account {
                return;
            }
            match result {
                Ok(_) => {
                    shell
                        .catalog_epoch
                        .set(shell.catalog_epoch.get().wrapping_add(1));
                    shell.browser.borrow_mut().clear_account_pages();
                    shell.expire_saved_pages(account.as_deref());
                    shell.notify(success);
                    shell.load_current(true);
                }
                Err(message) => shell.fail("Couldn't update your library", &message),
            }
        });
    }

    fn show_new_page(self: &Rc<Self>) {
        self.catalog_epoch
            .set(self.catalog_epoch.get().wrapping_add(1));
        self.browser.borrow_mut().cancel_loading();
        self.render();
        self.scroller.vadjustment().set_value(0.0);
        self.load_current(false);
    }

    fn load_current(self: &Rc<Self>, force: bool) {
        let key = self.browser.borrow().current_key();
        if let Some(key) = key {
            self.load(key, force);
        }
    }

    fn load(self: &Rc<Self>, key: CatalogKey, force: bool) {
        if self.client.is_none() {
            self.browser.borrow_mut().fail_offline(key);
            self.render();
            return;
        }
        let slot = self.saved_slot(&key);
        if !force {
            // A page seen before, in this run or an earlier one, is drawn from its copy at once.
            let saved = slot
                .as_ref()
                .and_then(|(scope, name)| self.saved_pages.get(scope, name));
            if let Some((page, saved_at)) = saved {
                self.browser.borrow_mut().show_saved(&key, &page, saved_at);
            }
        }
        if let Some((browse_id, title, shape)) = self.personal_source(&key) {
            if !self.browser.borrow_mut().begin_personal(&key, force) {
                self.render();
                return;
            }
            let epoch = self.catalog_epoch.get();
            let weak = Rc::downgrade(self);
            self.render();
            let is_playlists = browse_id == LibrarySection::Playlists.browse_id();
            self.personal
                .browse(&browse_id, &title, None, shape, move |answer| {
                    let Some(shell) = weak.upgrade() else {
                        return;
                    };
                    if shell.catalog_epoch.get() != epoch {
                        return;
                    }
                    if matches!(key, CatalogKey::Playlist(_) | CatalogKey::Album(_))
                        && answer.as_ref().map_or(true, |page| {
                            page.shelves.is_empty() && page.tracks.is_empty()
                        })
                    {
                        shell.load_anonymous(key, true);
                        return;
                    }
                    if let Ok(page) = &answer {
                        shell.save_page(slot.as_ref(), page);
                        if is_playlists {
                            shell.show_sidebar_playlists(page);
                        }
                    }
                    shell
                        .browser
                        .borrow_mut()
                        .finish_personal(key.clone(), answer);
                    if shell.browser.borrow().current_key().as_ref() == Some(&key) {
                        shell.render();
                    }
                });
            return;
        }
        self.load_anonymous(key, force);
    }

    fn load_anonymous(self: &Rc<Self>, key: CatalogKey, force: bool) {
        let request = self.browser.borrow_mut().begin(&key, force);
        let Some((command, payload)) = request else {
            self.render();
            return;
        };
        let epoch = self.catalog_epoch.get();
        let slot = self.saved_slot(&key);
        self.render();
        self.send(command, payload, move |shell, answer| {
            if shell.catalog_epoch.get() != epoch {
                return;
            }
            if let Some(page) = answer
                .as_ref()
                .ok()
                .and_then(|response| response.payload.as_ref())
                .and_then(|payload| payload.catalog.as_ref())
            {
                shell.save_page(slot.as_ref(), page);
            }
            shell.browser.borrow_mut().finish(key.clone(), answer);
            // An answer for a page the user has left is kept for when they come back, not drawn
            // over the page they are on now.
            let current = shell.browser.borrow().current_key();
            if current.as_ref() == Some(&key) {
                shell.render();
            }
        });
    }

    /// Where the copy of `key` is kept: the active account's copies for a page read through its
    /// library, the shared catalog's otherwise, and none for a search.
    fn saved_slot(&self, key: &CatalogKey) -> Option<(String, String)> {
        let section = self.browser.borrow().library_section();
        let name = page_cache::name_for(key, section.browse_id())?;
        let scope = if self.personal_source(key).is_some() {
            self.facts.borrow().active_account_id.clone()?
        } else {
            page_cache::CATALOG_SCOPE.to_owned()
        };
        Some((scope, name))
    }

    fn save_page(&self, slot: Option<&(String, String)>, page: &CatalogPage) {
        let Some((scope, name)) = slot else {
            return;
        };
        // A copy for an account that is no longer the active one is not kept under it.
        if scope != page_cache::CATALOG_SCOPE
            && self.facts.borrow().active_account_id.as_deref() != Some(scope.as_str())
        {
            return;
        }
        self.saved_pages.put(scope, name, page, SystemTime::now());
    }

    /// After the listener changes their library, every copy kept for it is refreshed on its next
    /// showing, though still shown meanwhile.
    fn expire_saved_pages(&self, account: Option<&str>) {
        if let Some(account) = account {
            self.saved_pages.expire(account);
        }
    }

    fn show_sidebar_playlists(&self, page: &CatalogPage) {
        let view = PageView::from_wire(page);
        let playlists: Vec<goosic_shell_support::catalog::Card> = view
            .shelves
            .into_iter()
            .flat_map(|shelf| shelf.cards)
            .collect();
        self.sidebar.set_playlists(&playlists);
    }

    /// Reads the library's main pages in the background after sign-in, as the Windows shell
    /// does, so the first visit to each is instant as well. One at a time, and only those whose
    /// copy is not fresh already.
    fn warm_library(self: &Rc<Self>) {
        let Some(scope) = self.facts.borrow().active_account_id.clone() else {
            return;
        };
        self.warm_library_from(scope, 0);
    }

    fn warm_library_from(self: &Rc<Self>, scope: String, index: usize) {
        const SECTIONS: [LibrarySection; 3] = [
            LibrarySection::Playlists,
            LibrarySection::Artists,
            LibrarySection::Albums,
        ];
        let Some(section) = SECTIONS.get(index).copied() else {
            return;
        };
        if self.facts.borrow().active_account_id.as_deref() != Some(scope.as_str()) {
            return;
        }
        let key = CatalogKey::Route(Route::Library);
        let Some(name) = page_cache::name_for(&key, section.browse_id()) else {
            return;
        };
        let saved_at = self.saved_pages.get(&scope, &name).map(|(_, at)| at);
        if page_cache::verdict(saved_at, SystemTime::now(), page_cache::lifetime(&key))
            == Verdict::Serve
        {
            self.warm_library_from(scope, index + 1);
            return;
        }
        let weak = Rc::downgrade(self);
        self.personal.browse(
            section.browse_id(),
            section.title(),
            None,
            section.shape(),
            move |answer| {
                let Some(shell) = weak.upgrade() else {
                    return;
                };
                match answer {
                    Ok(page) => {
                        let slot = (scope.clone(), name);
                        shell.save_page(Some(&slot), &page);
                        if section == LibrarySection::Playlists {
                            shell.show_sidebar_playlists(&page);
                        }
                    }
                    Err(message) => {
                        diag!("goosic: library warm-up skipped {name}: {message}");
                    }
                }
                shell.warm_library_from(scope, index + 1);
            },
        );
    }

    fn personal_source(&self, key: &CatalogKey) -> Option<(String, String, &'static str)> {
        self.facts.borrow().active_account_id.as_ref()?;
        match key {
            CatalogKey::Route(Route::Home) => {
                Some(("FEmusic_home".into(), "Home".into(), "shelves"))
            }
            CatalogKey::Route(Route::Library) => {
                let section = self.browser.borrow().library_section();
                Some((
                    section.browse_id().into(),
                    section.title().into(),
                    section.shape(),
                ))
            }
            CatalogKey::Playlist(id) => Some((
                if id.starts_with("VL") {
                    id.clone()
                } else {
                    format!("VL{id}")
                },
                "Playlist".into(),
                "tracks",
            )),
            CatalogKey::Album(id) => Some((id.clone(), "Album".into(), "tracks")),
            _ => None,
        }
    }

    fn render(&self) {
        self.keep_clocks();
        let facts = self.facts.borrow().clone();
        let avatar_url = facts
            .active_account_id
            .as_deref()
            .and_then(|id| facts.accounts.iter().find(|account| account.id == id))
            .and_then(|account| account.avatar_url.as_deref());
        self.sidebar
            .show_account(facts.account.as_deref(), avatar_url);
        let detail = if !facts.connected {
            "Offline"
        } else if facts.account.is_some() {
            "Signed in"
        } else {
            "Browsing as a guest"
        };
        self.sidebar.connection.set_label(detail);
        self.sidebar.update_account_menu(&facts);
        let (rows, searching, menu) = {
            let browser = self.browser.borrow();
            let rows = browser.rows(&facts);
            let menu = browser
                .detail()
                .map(|entity| PageMenu::from_rows(entity, &rows, browser.can_find_tracks()));
            (rows, browser.shows_search_bar(), menu)
        };
        self.page_toolbar.update(menu);
        self.start_pending_play(&rows);
        ui::set_rows(&self.rows, rows);
        self.search_bar.set_visible(searching);
        self.apply_layout();
    }

    /// A page's Shuffle button: the whole list, shuffled.
    fn shuffle_play(self: &Rc<Self>, tracks: Rc<[Track]>) {
        self.launch(&tracks, None, Some(true));
    }

    /// A page's Play button: the whole list, in order.
    fn play_all(self: &Rc<Self>, tracks: Rc<[Track]>) {
        self.launch(&tracks, None, Some(false));
    }

    /// Plays a list the way the page it is on means it: an album, a playlist, Liked Music or an
    /// artist in order; a search result or a shelf card as a station of its own.
    fn launch(self: &Rc<Self>, tracks: &[Track], start: Option<usize>, shuffle: Option<bool>) {
        if tracks.is_empty() {
            return;
        }
        let (surface, (source_title, source_key)) = {
            let browser = self.browser.borrow();
            (browser.launch_surface(), browser.launch_source())
        };
        let kind = if shuffle.is_some() {
            LaunchKind::Ordered
        } else {
            launch_kind_for(surface)
        };
        let command = Command::Launch {
            tracks: tracks.iter().map(queue_track).collect(),
            start,
            kind,
            source_title,
            source_key,
            shuffle,
        };
        self.move_queue(command, tracks);
    }

    fn like_current_track(self: &Rc<Self>) {
        let id = self
            .player
            .borrow()
            .current
            .as_ref()
            .map(|track| track.video_id.clone());
        if let Some(id) = id {
            self.like_track(id);
        }
    }

    // MARK: playback

    /// Plays `track`, chosen from `context`. A song chosen on its own, like a shelf card, starts a
    /// station from itself.
    pub fn play(self: &Rc<Self>, track: Track, context: Rc<[Track]>) {
        if context.is_empty() {
            let command = Command::Launch {
                tracks: vec![queue_track(&track)],
                start: Some(0),
                kind: LaunchKind::Station,
                source_title: None,
                source_key: None,
                shuffle: None,
            };
            return self.move_queue(command, std::slice::from_ref(&track));
        }
        let start = context
            .iter()
            .position(|candidate| candidate.id == track.id);
        self.launch(&context, start.or(Some(0)), None);
    }

    /// Plays the queue from `index`, for a row chosen in the queue panel.
    fn play_queued(self: &Rc<Self>, index: usize) {
        let entry = self.player.borrow().entry_at(index);
        if let Some(entry) = entry {
            self.move_queue(Command::Jump { entry }, &[]);
        }
    }

    fn enqueue(self: &Rc<Self>, track: Track, next: bool) {
        if self.facts.borrow().account_busy
            || self.player.borrow().transition() != PlaybackTransition::Idle
        {
            return self.set_status(PENDING);
        }
        let title = track.title.clone();
        let command = if next {
            Command::PlayNext {
                track: queue_track(&track),
            }
        } else {
            Command::AddToQueue {
                track: queue_track(&track),
            }
        };
        self.queue(command, std::slice::from_ref(&track));
        self.notify(&format!(
            "{title} {}.",
            if next {
                "will play next"
            } else {
                "was added to Up Next"
            }
        ));
        self.queue_visible.set(true);
        self.lyrics.borrow_mut().visible = false;
        self.save_preferences(PreferencesPatch {
            queue_visible: Some(true),
            ..Default::default()
        });
        self.sync_side_panels();
    }

    fn edit_queue(self: &Rc<Self>, edit: QueueEdit) {
        if self.facts.borrow().account_busy
            || self.player.borrow().transition() != PlaybackTransition::Idle
        {
            return self.set_status(PENDING);
        }
        let commands: Vec<Command> = {
            let player = self.player.borrow();
            let now = player.seconds(Instant::now());
            match edit {
                QueueEdit::Remove(index) => player
                    .entry_at(index)
                    .map(|entry| Command::Remove { entry })
                    .into_iter()
                    .collect(),
                QueueEdit::Move(from, to) => {
                    let mut order: Vec<u64> = (0..player.queue.len())
                        .filter_map(|row| player.entry_at(row))
                        .collect();
                    if from < order.len() && to < order.len() && from != to {
                        let entry = order.remove(from);
                        order.insert(to, entry);
                        vec![Command::Reorder { entries: order }]
                    } else {
                        Vec::new()
                    }
                }
                QueueEdit::ClearUpcoming => vec![Command::ClearUpcoming { now }],
                QueueEdit::UndoClear => vec![Command::UndoClear { now }],
            }
        };
        for command in commands {
            self.queue(command, &[]);
        }
    }

    /// Why the queue may not move to another song right now, if it may not.
    fn queue_move_blocked(&self) -> Option<&'static str> {
        let player = self.player.borrow();
        if self.facts.borrow().account_busy {
            Some(ACCOUNT_CHANGING)
        } else if player.transition() != PlaybackTransition::Idle {
            Some(PENDING)
        } else if player.advertisement {
            Some(IN_ADVERTISEMENT)
        } else if self.client.is_none() {
            Some("Connect to the Rust service before playing.")
        } else {
            None
        }
    }

    /// A command that may start another song, sent only when one may start.
    fn move_queue(self: &Rc<Self>, command: Command, carried: &[Track]) {
        if let Some(reason) = self.queue_move_blocked() {
            // Waiting out an ad is the one block a listener can act on, so it is said aloud.
            return if reason == IN_ADVERTISEMENT {
                self.notify("You can change songs when the ad ends.")
            } else {
                self.set_status(reason)
            };
        }
        self.queue(command, carried);
    }

    /// Hands a command to the shared queue engine and carries out what it answers, in order.
    fn queue(self: &Rc<Self>, command: Command, carried: &[Track]) {
        let effects = self.player.borrow_mut().queue_command(command, carried);
        for effect in effects {
            match effect {
                Effect::Play { entry } => {
                    let track = self.player.borrow().entry_track(entry);
                    if let Some(track) = track {
                        self.begin_entry(track);
                    }
                }
                Effect::SeekToStart => self.seek(0.0),
                Effect::FetchRadio {
                    request,
                    seed_video_id,
                    continuation,
                    ..
                } => self.fetch_radio(request, seed_video_id, continuation),
                Effect::StopForSleep => self.pause_for_sleep(),
                Effect::SavePreferences { shuffle, repeat } => {
                    self.facts.borrow_mut().shuffle = shuffle;
                    self.save_preferences(PreferencesPatch {
                        shuffle: Some(shuffle),
                        repeat_mode: Some(repeat.raw_value().to_owned()),
                        ..Default::default()
                    });
                }
                Effect::Notice { text } => self.queue_notice(&text),
            }
        }
        // Drawn once the signal that asked has returned: a queue row may have asked to remove
        // itself.
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(shell) = weak.upgrade() {
                shell.refresh_player();
            }
        });
    }

    /// Loads the song the engine chose, asking Rust for the official player first if needed.
    fn begin_entry(self: &Rc<Self>, track: Track) {
        if self.player.borrow().transition() != PlaybackTransition::Idle {
            return self.set_status(PENDING);
        }
        let owner = self.player.borrow().lease.owner;
        match owner {
            Owner::OfficialWebView => self.load_official(track),
            _ => self.claim_official(track),
        }
    }

    /// Fetches the page of recommendations the engine asked for and hands it back.
    ///
    /// Recommendations are the anonymous catalog's: the GTK shell has no reader inside an
    /// account's profile, so the engine is never given an account for its radio.
    fn fetch_radio(self: &Rc<Self>, request: u64, seed: String, continuation: Option<String>) {
        let payload = RequestPayload {
            catalog_id: Some(seed),
            continuation,
            ..Default::default()
        };
        self.send("catalog.radio", payload, move |shell, answer| {
            let page = match answer {
                Ok(response) => response.payload.and_then(|payload| payload.catalog),
                Err(error) => {
                    let (code, message) = error.describe();
                    shell.queue(Command::RadioFailed { request }, &[]);
                    if code != "catalogEmpty" {
                        shell.fail("Couldn't start the station", &message);
                    }
                    return;
                }
            };
            let next_cursor = page.as_ref().and_then(|page| page.next_cursor.clone());
            let tracks = page
                .map(|page| PageView::from_wire(&page).tracks)
                .unwrap_or_default();
            let command = Command::RadioLoaded {
                request,
                tracks: tracks.iter().map(queue_track).collect(),
                next_cursor,
            };
            shell.queue(command, &tracks);
        });
    }

    /// Asks Rust for the official player's lease; the page loads only once it is granted.
    fn claim_official(self: &Rc<Self>, track: Track) {
        let (token, generation) = {
            let mut player = self.player.borrow_mut();
            (
                player.begin_transition(PlaybackTransition::Claiming),
                player.lease.generation,
            )
        };
        self.set_status("Asking Rust for the official player…");
        let payload = RequestPayload {
            owner: Some(Owner::OfficialWebView),
            generation: Some(generation),
            ..Default::default()
        };
        self.send("playback.claim", payload, move |shell, answer| {
            if !shell
                .player
                .borrow()
                .is_current(token, PlaybackTransition::Claiming)
            {
                return;
            }
            shell.player.borrow_mut().finish_transition(token);
            match answer {
                Ok(response) => {
                    shell.apply_lease(&response);
                    let granted = shell.player.borrow().lease.owner == Owner::OfficialWebView;
                    if granted {
                        shell.load_official(track);
                    } else {
                        shell.set_status("Rust did not grant the official player.");
                    }
                }
                Err(error) => {
                    let (_, message) = error.describe();
                    shell.set_status(&format!("Rust refused the official player: {message}"));
                }
            }
        });
    }

    /// Loads `track` into the official renderer under the lease already held.
    ///
    /// The stall recovery's own reload comes here too, flagged on the player so the song's
    /// recovery and resume position survive `begin_track`.
    fn load_official(self: &Rc<Self>, track: Track) {
        let grant = match self.player.borrow().official_grant() {
            Ok(grant) => grant,
            Err(refusal) => return self.set_status(refusal.describe()),
        };
        let (changed, volume, muted, start_paused) = {
            let mut player = self.player.borrow_mut();
            let changed =
                player.current.as_ref().map(|current| &current.video_id) != Some(&track.video_id);
            player.current = Some(track.clone());
            player.begin_track();
            player.begin_load();
            let start_paused = player.take_pause_next_load();
            (changed, player.volume, player.muted, start_paused)
        };
        self.official.load(&track.video_id, grant, volume, muted, 0);
        if start_paused {
            self.official.pause();
        }
        self.watch_start();
        if changed {
            self.lyrics.borrow_mut().track_changed();
            self.load_lyrics();
        }
        self.refresh_player();
    }

    /// The official renderer crashed or its page failed to load. The track is reloaded once under
    /// the lease already held, after a moment for WebKit to bring up a new process; a second loss
    /// for the same track stops and says so, and the listener's next play starts over.
    fn official_renderer_lost(self: &Rc<Self>, loss: RendererLoss) {
        let recovery = self.player.borrow_mut().renderer_lost(loss);
        self.refresh_player();
        match recovery {
            Recovery::Reload => {
                self.set_status("The official player stopped unexpectedly; reloading it.");
                let weak = Rc::downgrade(self);
                glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
                    let Some(shell) = weak.upgrade() else {
                        return;
                    };
                    let track = shell.player.borrow().current.clone();
                    if let Some(track) = track {
                        shell.load_official(track);
                    }
                });
            }
            Recovery::GiveUp => self.notify("Playback stopped. Press play to try again."),
        }
    }

    /// Handles YouTube Music replacing a video before the requested song was heard playing.
    /// Another version of the same song is adopted up to `MAX_ADOPTIONS` times under the same
    /// lease, because the page can swap a song for its video and back again; anything else
    /// is treated as a refusal, marked dimmed, and skipped while preserving any user pause.
    fn official_swapped_early(self: &Rc<Self>, swap: official_host::PageSwapReport) {
        if self.facts.borrow().account_busy {
            return;
        }
        let (owner, loaded, current_title, generation, volume, muted, listener_paused) = {
            let player = self.player.borrow();
            (
                player.lease.owner,
                self.official.loaded_video_id(),
                player.current.as_ref().map(|t| t.title.clone()),
                player.lease.generation,
                player.volume,
                player.muted,
                player.listener_paused,
            )
        };
        if owner != Owner::OfficialWebView {
            return;
        }
        let early = EarlySwitch {
            requested_video_id: &swap.requested_video_id,
            page_video_id: &swap.page_video_id,
            page_title: &swap.page_title,
            adoptions: swap.adoptions,
        };
        match decide_early_switch(
            &early,
            loaded.as_deref(),
            current_title.as_deref().unwrap_or(""),
        ) {
            EarlySwitchDecision::Ignore => {}
            EarlySwitchDecision::Adopt { video_id } => {
                let grant = match self.player.borrow().official_grant_for(generation) {
                    Ok(grant) => grant,
                    Err(refusal) => return self.set_status(refusal.describe()),
                };
                self.player.borrow_mut().begin_load();
                self.official
                    .load(&video_id, grant, volume, muted, swap.adoptions + 1);
                if listener_paused {
                    self.official.pause();
                }
            }
            EarlySwitchDecision::Refused => {
                self.skip_unplayable(swap.requested_video_id, "isn’t available to play here")
            }
        }
    }

    /// Marks the requested song as one the page will not play, says so, and moves the queue past
    /// it like a finished song, keeping a pause the listener pressed meanwhile. The shared engine
    /// leaves it out of new queues and radio for the rest of the session.
    fn skip_unplayable(self: &Rc<Self>, requested_video_id: String, reason: &str) {
        let title = {
            let mut player = self.player.borrow_mut();
            let refused_id = player
                .current
                .as_ref()
                .map(|t| t.video_id.clone())
                .unwrap_or_else(|| requested_video_id.clone());
            player.refused_video_ids.insert(refused_id.clone());
            player.queue_command(
                Command::Refused {
                    video_id: refused_id,
                },
                &[],
            );
            player.awaiting_start = false;
            player.pause_next_load = player.listener_paused;
            player
                .current
                .as_ref()
                .map_or_else(|| "This song".to_owned(), |t| t.title.clone())
        };
        self.official.pause();
        self.official_moved_on(requested_video_id);
        self.player.borrow_mut().pause_next_load = false;
        self.notify(&format!("“{title}” {reason}, so it was skipped."));
        self.render_soon();
    }

    /// Watches a requested song until it is heard: asks the page once to play a song it loaded
    /// and left paused, and gives up on one that never starts, as macOS and Windows do.
    fn watch_start(self: &Rc<Self>) {
        let watch = self.player.borrow().start_watch;
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
            let Some(shell) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let (action, requested) = {
                let player = shell.player.borrow();
                if player.start_watch != watch || player.lease.owner != Owner::OfficialWebView {
                    return glib::ControlFlow::Break;
                }
                let since = player
                    .loaded_at
                    .map_or(f64::NAN, |at| at.elapsed().as_secs_f64());
                let action = start_watch(
                    since,
                    !player.awaiting_start,
                    player.listener_took_over,
                    player.start_nudged,
                );
                (action, player.current.as_ref().map(|t| t.video_id.clone()))
            };
            match action {
                StartWatchAction::Wait => glib::ControlFlow::Continue,
                StartWatchAction::Nudge => {
                    shell.player.borrow_mut().start_nudged = true;
                    // The nudge is a play like any other: it needs the lease Rust still holds.
                    let grant = shell.player.borrow().official_grant();
                    match grant {
                        Ok(grant) => shell.official.play(grant),
                        Err(refusal) => {
                            shell.set_status(refusal.describe());
                            return glib::ControlFlow::Break;
                        }
                    }
                    glib::ControlFlow::Continue
                }
                StartWatchAction::GiveUp => {
                    diag!("goosic: the requested track never started; treating it as unplayable");
                    shell.skip_unplayable(requested.unwrap_or_default(), "didn’t start playing");
                    glib::ControlFlow::Break
                }
                StartWatchAction::Done => {
                    shell.player.borrow_mut().awaiting_start = false;
                    shell.refresh_player();
                    glib::ControlFlow::Break
                }
            }
        });
    }

    /// A report from the official page that passed the bridge's checks.
    fn receive_official(self: &Rc<Self>, event: BridgeEvent) {
        let loaded = self.official.loaded_video_id();
        let (push, advance, sequence, nudge, repause, stall) = {
            let mut player = self.player.borrow_mut();
            let sample = ReportedSample {
                generation: event.generation,
                video_id: &event.video_id,
                current_time: event.current_time,
                duration: event.duration,
            };
            if !believes_sample(
                Owner::OfficialWebView,
                &player.lease,
                loaded.as_deref(),
                &sample,
            ) {
                return;
            }
            player.confirmed = true;
            player.paused = event.state != "playing";
            // The page started the song on its own after the computer woke: pause it again, as
            // the listener's pause, so the nudge and the end guard below treat it that way.
            let repause = player.sleep_hold.should_repause(&event.state, hold_clock());
            if repause {
                player.listener_paused = true;
                player.start_pending = false;
            }
            player.advertisement = event.is_advertisement;
            player.current_time = event.current_time;
            player.duration = event.duration;
            let now = Instant::now();
            player.last_sample_at = Some(now);
            let listener_paused = player.listener_paused;
            let watched = player.watch.observe(
                &WatchSample {
                    state: &event.state,
                    position: event.current_time,
                    duration: event.duration,
                    is_advertisement: event.is_advertisement,
                    listener_paused,
                    // A pause request sets the listener's intent at once, before the page
                    // confirms it, so there is no separate pending pause to report.
                    pause_requested: false,
                },
                now,
            );
            match watched {
                WatchChange::Interrupted(kind) => diag!(
                    "goosic: playback interrupted ({kind:?}) at {:.1}/{:.1}s of {}, state {}{}",
                    event.current_time,
                    event.duration,
                    event.video_id,
                    event.state,
                    if event.is_advertisement {
                        ", advertisement"
                    } else {
                        ""
                    }
                ),
                WatchChange::Recovered => {
                    diag!("goosic: playback recovered at {:.1}s", event.current_time)
                }
                WatchChange::Unchanged => {}
            }
            let stall = {
                let stalled = player.watch.interruption() == Some(PlaybackInterruption::Stalled);
                let step =
                    player
                        .stall
                        .step(stalled, event.is_advertisement, event.current_time, now);
                let resume = (event.state == "playing" && !event.is_advertisement)
                    .then(|| player.resume_after_stall.take())
                    .flatten();
                match (step, resume) {
                    (StallStep::Reseek { position }, _) => {
                        diag!("goosic: stall: seeking in place at {position:.1}s");
                        Some(StallAction::Seek(position))
                    }
                    (StallStep::Reload { position }, _) => {
                        diag!("goosic: stall: still stalled, reloading at {position:.1}s");
                        player.stall_reload = true;
                        player.resume_after_stall = resume_position(position);
                        Some(StallAction::Reload)
                    }
                    (StallStep::GiveUp, _) => {
                        diag!("goosic: stall: recovery did not help, telling the listener");
                        None
                    }
                    (_, Some(position)) => {
                        diag!("goosic: stall: resuming the reloaded song at {position:.1}s");
                        Some(StallAction::Seek(position))
                    }
                    _ => None,
                }
            };
            let sync = volume_sync(
                player.volume_applied_for_load,
                event.is_advertisement,
                event.volume,
                event.muted,
                player.volume,
                player.muted,
            );
            let push = match sync {
                VolumeSync::Ignore => None,
                VolumeSync::Follow { volume, muted } => ((volume - player.volume).abs() > 0.01
                    || muted != player.muted)
                    .then_some((player.volume, player.muted)),
                VolumeSync::PushStored => {
                    player.volume_applied_for_load = true;
                    Some((player.volume, player.muted))
                }
                VolumeSync::AlreadyMatches => {
                    player.volume_applied_for_load = true;
                    None
                }
            };
            let settled = player
                .pending_seek
                .is_some_and(|seek| seek.is_settled_by(event.current_time, Instant::now()));
            if settled {
                player.pending_seek = None;
            }
            // The sample already matched the requested load, advertisement included.
            let verdict = player.end_guard.observe(
                true,
                event.is_advertisement,
                &event.state,
                event.current_time,
                event.duration,
                listener_paused,
            );
            let (advance, resume) = (verdict.advance, verdict.resume);
            // A song the page stopped delivering is said so and no longer spins as loading.
            player.buffering =
                event.buffering.unwrap_or(false) && player.shown_interruption().is_none();
            if event.state == "playing" {
                // Heard: an advertisement counts, since the song follows it.
                player.awaiting_start = false;
            }
            // The page's own autoplay is not guaranteed: on a fresh profile YouTube Music loads
            // the track paused. The user asked for this track to play, so the load's first paused
            // report is answered with one play request — once, so a pause the user makes is kept.
            let nudge = player.start_pending
                && !player.listener_paused
                && !event.is_advertisement
                && event.state == "paused";
            if nudge || event.state == "playing" {
                player.start_pending = false;
            }
            if nudge {
                player.start_nudged = true;
            }
            let title = player
                .current
                .as_ref()
                .map_or(event.video_id.clone(), |track| track.title.clone());
            player.status = if let Some(kind) = player.shown_interruption() {
                kind.message(event.is_advertisement).to_owned()
            } else if event.is_advertisement {
                "An advertisement is playing. Goosic reports it and never skips it.".to_owned()
            } else {
                match event.state.as_str() {
                    "playing" => format!("Playing {title}."),
                    "paused" => format!("Paused {title}."),
                    "ended" => format!("{title} ended."),
                    other => format!("The player reports {other}."),
                }
            };
            (
                push,
                advance,
                player.sample_sequence(event.sequence),
                (nudge || resume) && !repause,
                repause,
                stall,
            )
        };
        if repause {
            diag!("goosic: sleep hold: paused a song the page restarted after waking");
            self.official.pause();
        }
        if let Some((volume, muted)) = push {
            self.official.set_volume(volume);
            self.official.set_muted(muted);
        }
        if nudge {
            if let Ok(grant) = self.player.borrow().official_grant_for(event.generation) {
                self.official.play(grant);
            }
        }
        self.refresh_player();
        self.recheck_lyrics_length();
        let payload = RequestPayload {
            owner: Some(Owner::OfficialWebView),
            generation: Some(event.generation),
            sequence: Some(sequence),
            marker: Some(
                if event.is_advertisement {
                    "advertisement"
                } else {
                    "audio"
                }
                .to_owned(),
            ),
            ..Default::default()
        };
        self.send("playback.sample", payload, |shell, answer| {
            // Rust stays authoritative for the lease; an acknowledgement only repeats it.
            if let Ok(response) = answer {
                shell.apply_lease(&response);
            }
        });
        match stall {
            Some(StallAction::Seek(position)) => self.official.seek(position),
            // The load replaces the page that sent this sample, so it waits until this handler
            // has returned. The same song reloads under the lease already held.
            Some(StallAction::Reload) => {
                let weak = Rc::downgrade(self);
                glib::idle_add_local_once(move || {
                    let Some(shell) = weak.upgrade() else {
                        return;
                    };
                    let track = shell.player.borrow().current.clone();
                    match track {
                        Some(track) if !shell.facts.borrow().account_busy => {
                            shell.load_official(track)
                        }
                        _ => shell.player.borrow_mut().stall_reload = false,
                    }
                });
            }
            None => {}
        }
        if advance {
            self.advance_after_end();
        }
    }

    /// The official app followed its own queue. The requested track counts as finished, and
    /// Goosic's queue decides what plays, so the app never plays something nobody chose.
    fn official_moved_on(self: &Rc<Self>, _finished: String) {
        let advance = {
            let mut player = self.player.borrow_mut();
            if player.lease.owner != Owner::OfficialWebView || !player.end_guard.page_ended(true) {
                false
            } else {
                player.awaiting_start = false;
                player.paused = true;
                player.confirmed = false;
                true
            }
        };
        if advance {
            self.refresh_player();
            self.advance_after_end();
        }
    }

    /// Moves on when a song finishes: the shared engine decides what follows, including the
    /// radio that continues past the end of the queue.
    fn advance_after_end(self: &Rc<Self>) {
        let current = self
            .player
            .borrow()
            .current
            .as_ref()
            .map(|track| track.video_id.clone());
        if current.is_some() && *self.sleep_end_track.borrow() == current {
            self.sleep_end_track.borrow_mut().take();
            self.pause_for_sleep();
            return;
        }
        self.move_queue(Command::Ended, &[]);
    }

    /// Start Radio: what is playing, then its recommendations.
    fn start_radio(self: &Rc<Self>) {
        let seed = self.player.borrow().current.clone();
        if let Some(seed) = seed {
            self.start_radio_for(seed);
        }
    }

    fn toggle_pause(self: &Rc<Self>) {
        let (idle, paused, queued) = {
            let player = self.player.borrow();
            (
                player.transition() == PlaybackTransition::Idle,
                player.paused,
                player.queued().cloned(),
            )
        };
        if !idle {
            return self.set_status(PENDING);
        }
        let grant = self.player.borrow().official_grant().ok();
        if let Some(grant) = grant.filter(|grant| self.official.is_loaded_for(grant.generation())) {
            {
                let mut player = self.player.borrow_mut();
                player.listener_paused = !paused;
                player.listener_took_over = true;
                if paused {
                    // The listener's own Play ends any hold from the last sleep.
                    player.sleep_hold.release();
                }
            }
            if paused {
                self.official.play(grant);
                self.set_status("Play requested; waiting for the player to confirm.");
            } else {
                self.official.pause();
                self.set_status("Pause requested; waiting for the player to confirm.");
            }
            return;
        }
        let entry = queued.and_then(|_| self.player.borrow().current_entry());
        match entry {
            Some(entry) => self.move_queue(Command::Jump { entry }, &[]),
            None => self.notify("Choose a song to play."),
        }
    }

    fn previous(self: &Rc<Self>) {
        let position = {
            let player = self.player.borrow();
            if is_seekable(player.duration, player.lease.owner, player.advertisement) {
                player.current_time
            } else {
                0.0
            }
        };
        self.move_queue(Command::Previous { position }, &[]);
    }

    fn next(self: &Rc<Self>) {
        self.move_queue(Command::Next, &[]);
    }

    fn seek(self: &Rc<Self>, position: f64) {
        let target = {
            let player = self.player.borrow();
            if player.advertisement {
                Err("You can't skip ahead during an ad.")
            } else if player.transition() != PlaybackTransition::Idle
                || !is_seekable(player.duration, player.lease.owner, player.advertisement)
            {
                Err("")
            } else {
                clamp_seek(position, player.duration).ok_or("")
            }
        };
        match target {
            Ok(target) => {
                {
                    let mut player = self.player.borrow_mut();
                    player.pending_seek = Some(PendingSeek {
                        position: target,
                        requested_at: Instant::now(),
                    });
                }
                self.official.seek(target);
                self.refresh_player();
            }
            Err(reason) if !reason.is_empty() => self.notify(reason),
            // Put the slider back where the player really is.
            Err(_) => self.refresh_player(),
        }
    }

    fn set_volume(self: &Rc<Self>, volume: f64) {
        let Some(volume) = clamp_volume(volume) else {
            return;
        };
        {
            let mut player = self.player.borrow_mut();
            player.volume = volume;
            player.muted = false;
            player.volume_applied_for_load = true;
        }
        self.official.set_volume(volume);
        self.official.set_muted(false);
        self.save_preferences(PreferencesPatch {
            volume: Some(volume),
            muted: Some(false),
            ..Default::default()
        });
        self.refresh_player();
    }

    fn toggle_muted(self: &Rc<Self>) {
        let muted = {
            let mut player = self.player.borrow_mut();
            player.muted = !player.muted;
            player.volume_applied_for_load = true;
            player.muted
        };
        self.official.set_muted(muted);
        self.save_preferences(PreferencesPatch {
            muted: Some(muted),
            ..Default::default()
        });
        self.refresh_player();
    }

    fn toggle_shuffle(self: &Rc<Self>) {
        self.queue(Command::ToggleShuffle, &[]);
    }

    fn cycle_repeat(self: &Rc<Self>) {
        self.queue(Command::CycleRepeat, &[]);
    }

    fn toggle_autoplay(self: &Rc<Self>) {
        let autoplay = !self.player.borrow().autoplay;
        self.queue(Command::SetAutoplay { enabled: autoplay }, &[]);
        self.facts.borrow_mut().autoplay = autoplay;
        self.save_preferences(PreferencesPatch {
            autoplay: Some(autoplay),
            ..Default::default()
        });
    }

    /// Stops playback and gives the lease back. The renderer is quiesced first and forgets its
    /// load's identity before Rust hears about it, so no late report can follow the release.
    fn release_playback(self: &Rc<Self>) {
        let start = {
            let mut player = self.player.borrow_mut();
            if player.transition() != PlaybackTransition::Idle {
                Err(PENDING)
            } else if player.lease.owner == Owner::None {
                Err("Nothing is playing.")
            } else {
                player.confirmed = false;
                Ok((
                    player.lease.owner,
                    player.begin_transition(PlaybackTransition::Releasing),
                ))
            }
        };
        let (owner, token) = match start {
            Ok(start) => start,
            Err(reason) => return self.set_status(reason),
        };
        self.set_status("Stopping playback…");
        let weak = Rc::downgrade(self);
        self.official.quiesce(move || {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if !shell
                .player
                .borrow()
                .is_current(token, PlaybackTransition::Releasing)
            {
                return;
            }
            shell.official.invalidate_expectations();
            shell.send_release(owner, token);
        });
    }

    fn send_release(self: &Rc<Self>, owner: Owner, token: u64) {
        let generation = self.player.borrow().lease.generation;
        let payload = RequestPayload {
            owner: Some(owner),
            generation: Some(generation),
            ..Default::default()
        };
        self.send("playback.release", payload, move |shell, answer| {
            if !shell
                .player
                .borrow()
                .is_current(token, PlaybackTransition::Releasing)
            {
                return;
            }
            let released = answer.is_ok();
            if let Ok(response) = &answer {
                shell.apply_lease(response);
            }
            {
                let mut player = shell.player.borrow_mut();
                player.current = None;
                player.begin_track();
                player.start_pending = false;
                player.awaiting_start = false;
                player.finish_transition(token);
            }
            shell.lyrics.borrow_mut().track_changed();
            shell.load_lyrics();
            if owner == Owner::OfficialWebView {
                // A released page keeps reporting that it is paused; blanking it ends that.
                shell.official.detach(|| {});
            }
            shell.set_status(if released {
                "Playback stopped and released."
            } else {
                "Rust did not confirm the release."
            });
        });
    }

    fn host_status(self: &Rc<Self>, message: String) {
        let owned = self.player.borrow().lease.owner == Owner::OfficialWebView;
        if owned {
            self.set_status(&message);
        }
    }

    fn host_diagnostics(self: &Rc<Self>, report: String) {
        *self.diagnostics.borrow_mut() = report;
    }

    /// Records the lease a response carries, if it carries one.
    fn apply_lease(&self, response: &ResponseEnvelope) {
        let state = response
            .payload
            .as_ref()
            .and_then(|payload| payload.state.clone());
        if let Some(state) = state {
            // Every sample's acknowledgement carries the lease again; only a different one has
            // anything new to show.
            let changed = self.player.borrow_mut().apply_lease(state);
            if changed {
                self.refresh_player();
            }
        }
    }

    // MARK: accounts

    fn load_accounts(self: &Rc<Self>) {
        self.send(
            "accounts.get",
            RequestPayload::default(),
            |shell, answer| match answer {
                Ok(response) => {
                    if let Some(snapshot) = response.payload.and_then(|payload| payload.accounts) {
                        let initial = !shell.accounts_read.get();
                        shell.apply_accounts(snapshot, initial);
                    }
                }
                Err(error) => {
                    let (_, message) = error.describe();
                    shell.fail("Couldn't load your accounts", &message);
                }
            },
        );
    }

    /// Takes a snapshot of the accounts unless a newer one is already shown, so a late answer
    /// cannot bring back an account that was just removed.
    fn apply_accounts(self: &Rc<Self>, snapshot: AccountsSnapshot, initial: bool) {
        if !login::accepts_snapshot_epoch(snapshot.epoch, self.account_epoch.get(), initial) {
            return;
        }
        let previous = self.facts.borrow().active_account_id.clone();
        let previous_accounts: HashSet<String> = self
            .facts
            .borrow()
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        self.account_epoch.set(snapshot.epoch);
        self.accounts_read.set(true);
        let profile = {
            let mut facts = self.facts.borrow_mut();
            let active = login::active_account(&snapshot);
            facts.account = active.map(|account| account.display_name.clone());
            facts.active_account_id = active.map(|account| account.id.clone());
            let profile =
                active.and_then(|account| Uuid::parse_str(&account.webkit_profile_id).ok());
            facts.accounts = snapshot.accounts.clone();
            profile
        };
        if self.facts.borrow().active_account_id != previous {
            self.catalog_epoch
                .set(self.catalog_epoch.get().wrapping_add(1));
            self.browser.borrow_mut().clear_account_pages();
        }
        self.render_soon();
        // An account remembered from the last run is where this run starts, not a change to make:
        // nothing plays yet, so its profile is bound directly.
        if initial && self.player.borrow().lease.owner == Owner::None {
            self.official
                .bind_profile(profile.unwrap_or(goosic_shell_support::bridge::GUEST_PROFILE_ID));
        }
        if initial {
            self.personal.bind(profile);
            self.restore_saved_queue();
            self.load_current(false);
            self.warm_library();
        }
        // Copies kept for an account that is gone are deleted with it.
        let present: HashSet<String> = self
            .facts
            .borrow()
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        for removed in previous_accounts.difference(&present) {
            self.saved_pages.forget(removed);
        }
    }

    /// Puts last run's queue back, once, when the accounts are first known, since a queue is
    /// restored only into the account it was built under. Nothing plays: the queue is shown, and
    /// the first sound still waits for the listener and Rust's lease.
    fn restore_saved_queue(self: &Rc<Self>) {
        let account = self.facts.borrow().active_account_id.clone();
        let restored = web_profile::read_saved_queue()
            .as_deref()
            .and_then(SavedQueue::from_json)
            .is_some_and(|saved| {
                self.player
                    .borrow_mut()
                    .restore_queue(saved, account.as_deref())
            });
        // Whatever was read, this run's queue is now the one to keep. A file that was refused,
        // for another account or past repair, is replaced the next time the queue changes.
        self.saved_queue_version
            .set(Some(self.player.borrow().saved_queue_version()));
        if restored {
            self.refresh_player();
            self.render_soon();
        }
        self.keep_clocks();
    }

    /// Writes the queue if it changed since the last write. It is saved under the active account:
    /// every account change resets the queue before the new account becomes the active one, so a
    /// queue built under one account is never written as another's.
    fn save_queue(&self) {
        let Some(written) = self.saved_queue_version.get() else {
            return;
        };
        let (version, text) = {
            let player = self.player.borrow();
            let account = self.facts.borrow().active_account_id.clone();
            (
                player.saved_queue_version(),
                player
                    .saved_queue(account.as_deref())
                    .map(|saved| saved.to_json()),
            )
        };
        if version == written {
            return;
        }
        match web_profile::write_saved_queue(text.as_deref()) {
            Ok(()) => self.saved_queue_version.set(Some(version)),
            Err(error) => diag!("goosic: could not save the queue: {error}"),
        }
    }

    /// The web profile of `account_id`, or the guest's.
    fn profile_for(&self, account_id: Option<&str>) -> Uuid {
        let facts = self.facts.borrow();
        account_id
            .and_then(|id| facts.accounts.iter().find(|account| account.id == id))
            .and_then(|account| Uuid::parse_str(&account.webkit_profile_id).ok())
            .unwrap_or(goosic_shell_support::bridge::GUEST_PROFILE_ID)
    }

    fn active_profile(&self) -> Uuid {
        let active = self.facts.borrow().active_account_id.clone();
        self.profile_for(active.as_deref())
    }

    /// Opens Google's sign-in in a window of its own, once playback has let go.
    pub fn sign_in(self: &Rc<Self>) {
        if !self.begin_account_operation() {
            return;
        }
        self.prepare_for_account_change(
            |shell| shell.open_sign_in(),
            |shell, message| shell.end_account_operation(&message, AccountOutcome::Failed),
        );
    }

    pub fn switch_account(self: &Rc<Self>, id: String) {
        let switchable = {
            let facts = self.facts.borrow();
            facts.accounts.iter().any(|account| account.id == id)
                && facts.active_account_id.as_deref() != Some(id.as_str())
        };
        if !switchable || !self.begin_account_operation() {
            return;
        }
        self.change_account(Some(id.clone()), Some(id), None);
    }

    pub fn sign_out(self: &Rc<Self>) {
        let signed_in = self.facts.borrow().active_account_id.is_some();
        if !signed_in || !self.begin_account_operation() {
            return;
        }
        self.change_account(None, None, None);
    }

    pub fn remove_account(self: &Rc<Self>, id: String) {
        let (known, target) = {
            let facts = self.facts.borrow();
            let known = facts.accounts.iter().any(|account| account.id == id);
            let active = facts.active_account_id.clone();
            let target = if active.as_deref() == Some(id.as_str()) {
                None
            } else {
                active
            };
            (known, target)
        };
        if !known {
            return;
        }
        let removed = self.profile_for(Some(&id));
        if !self.begin_account_operation() {
            return;
        }
        self.change_account(Some(id), target, Some(removed));
    }

    fn begin_account_operation(self: &Rc<Self>) -> bool {
        let busy = self.facts.borrow().account_busy;
        let (advertisement, transition) = {
            let player = self.player.borrow();
            (player.advertisement, player.transition())
        };
        let refusal = if !login::can_interact(busy) {
            Some("An account change is already in progress.")
        } else if advertisement {
            Some(ACCOUNTS_AFTER_AD)
        } else if !login::can_start_account_transition(advertisement, transition) {
            Some(PENDING)
        } else if self.client.is_none() {
            Some("Connect to the Rust service before changing accounts.")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            // Waiting out an ad is the one refusal a listener can act on.
            if refusal == ACCOUNTS_AFTER_AD {
                self.notify(refusal);
            } else {
                self.set_status(refusal);
            }
            return false;
        }
        self.facts.borrow_mut().account_busy = true;
        self.render_soon();
        true
    }

    /// Ends an account change. As in Apple Music, a change that went as asked (signed in,
    /// signed out, switched, cancelled) says nothing on the player bar, since the account
    /// menu already shows it; only a failure is told to the listener.
    fn end_account_operation(self: &Rc<Self>, message: &str, outcome: AccountOutcome) {
        self.facts.borrow_mut().account_busy = false;
        let profile = self
            .facts
            .borrow()
            .active_account_id
            .as_deref()
            .map(|_| self.active_profile());
        self.personal.bind(profile);
        self.render_soon();
        match outcome {
            AccountOutcome::Done => self.set_status(message),
            AccountOutcome::Failed => self.notify(message),
        }
        self.load_current(false);
        self.warm_library();
    }

    /// Stops whatever plays, gives its lease back and blanks the page before an account changes,
    /// so no renderer is bound to one account while Rust already answers for another.
    fn prepare_for_account_change(
        self: &Rc<Self>,
        then: impl FnOnce(&Rc<Shell>) + 'static,
        fail: impl FnOnce(&Rc<Shell>, String) + 'static,
    ) {
        let owner = self.player.borrow().lease.owner;
        if owner == Owner::None {
            let weak = Rc::downgrade(self);
            self.official.detach(move || {
                if let Some(shell) = weak.upgrade() {
                    then(&shell);
                }
            });
            return;
        }
        let token = {
            let mut player = self.player.borrow_mut();
            player.confirmed = false;
            player.begin_transition(PlaybackTransition::Releasing)
        };
        self.set_status("Stopping playback before the account changes…");
        let weak = Rc::downgrade(self);
        let release = move || {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if !shell
                .player
                .borrow()
                .is_current(token, PlaybackTransition::Releasing)
            {
                return;
            }
            shell.official.invalidate_expectations();
            let generation = shell.player.borrow().lease.generation;
            let payload = RequestPayload {
                owner: Some(owner),
                generation: Some(generation),
                ..Default::default()
            };
            shell.send("playback.release", payload, move |shell, answer| {
                if !shell
                    .player
                    .borrow()
                    .is_current(token, PlaybackTransition::Releasing)
                {
                    return;
                }
                match answer {
                    Ok(response) => {
                        shell.apply_lease(&response);
                        let weak = Rc::downgrade(shell);
                        shell.official.detach(move || {
                            if let Some(shell) = weak.upgrade() {
                                shell.player.borrow_mut().finish_transition(token);
                                then(&shell);
                            }
                        });
                    }
                    Err(error) => {
                        shell.player.borrow_mut().finish_transition(token);
                        let (_, message) = error.describe();
                        fail(
                            shell,
                            failure_text(
                                "Couldn't switch accounts",
                                &format!("playback did not stop: {message}"),
                                crate::diagnostics::enabled(),
                            ),
                        );
                    }
                }
            });
        };
        if owner == Owner::OfficialWebView {
            self.official.quiesce(release);
        } else {
            release();
        }
    }

    fn open_sign_in(self: &Rc<Self>) {
        self.clear_account_scoped();
        let (completed, cancelled) = (Rc::downgrade(self), Rc::downgrade(self));
        let host = LoginHost::open(
            &self.window,
            LoginHandlers {
                on_completed: Box::new(move |result| {
                    if let Some(shell) = completed.upgrade() {
                        shell.finish_sign_in(result);
                    }
                }),
                on_cancelled: Box::new(move || {
                    if let Some(shell) = cancelled.upgrade() {
                        shell.login.borrow_mut().take();
                        shell.end_account_operation("Sign-in cancelled.", AccountOutcome::Done);
                    }
                }),
            },
        );
        *self.login.borrow_mut() = Some(host);
        self.set_status("Sign in to Google in the window that opened.");
    }

    /// Stores the account Rust will know. Nothing about the sign-in is promoted yet.
    fn finish_sign_in(self: &Rc<Self>, result: LoginResult) {
        self.login.borrow_mut().take();
        let upsert = AccountUpsert {
            id: Some(result.account_id.hyphenated().to_string()),
            webkit_profile_id: result.profile_id.hyphenated().to_string(),
            display_name: result.summary.display_name.clone(),
            email: result.summary.email.clone(),
            channel: result.summary.channel.clone(),
            avatar_url: result.summary.avatar_url.clone(),
        };
        self.set_status("Saving the account…");
        let payload = RequestPayload {
            account: Some(upsert),
            ..Default::default()
        };
        self.send(
            "accounts.upsert",
            payload,
            move |shell, answer| match answer {
                Ok(response) => {
                    if let Some(snapshot) = response.payload.and_then(|payload| payload.accounts) {
                        shell.apply_accounts(snapshot, false);
                    }
                    shell.activate_signed_in(result);
                }
                Err(error) => {
                    web_profile::discard_staging(result.profile_id);
                    let (_, message) = error.describe();
                    shell.end_account_operation(
                        &failure_text(
                            "Couldn't finish signing in",
                            &message,
                            crate::diagnostics::enabled(),
                        ),
                        AccountOutcome::Failed,
                    );
                }
            },
        );
    }

    /// Activates the stored account, then makes the staged sign-in its profile. Only when all three
    /// have happened is anything kept; otherwise the account is removed again and the staging
    /// deleted, so a failure never leaves half an account behind.
    fn activate_signed_in(self: &Rc<Self>, result: LoginResult) {
        let account_id = result.account_id.hyphenated().to_string();
        let (token, generation) = {
            let mut player = self.player.borrow_mut();
            (
                player.begin_transition(PlaybackTransition::Releasing),
                player.lease.generation,
            )
        };
        let payload = RequestPayload {
            account_id: Some(account_id.clone()),
            generation: Some(generation),
            ..Default::default()
        };
        self.send("accounts.activate", payload, move |shell, answer| {
            if !shell
                .player
                .borrow()
                .is_current(token, PlaybackTransition::Releasing)
            {
                return;
            }
            let activated = match answer {
                Ok(response) => {
                    shell.apply_lease(&response);
                    if let Some(snapshot) = response.payload.and_then(|payload| payload.accounts) {
                        shell.apply_accounts(snapshot, false);
                    }
                    Ok(())
                }
                Err(error) => Err(error.describe().1),
            };
            let promoted =
                activated.is_ok() && web_profile::promote_staging(result.profile_id).is_ok();
            if login::can_commit_staging(true, activated.is_ok(), promoted) {
                shell.official.bind_profile(result.profile_id);
                shell.player.borrow_mut().finish_transition(token);
                shell.end_account_operation(
                    &format!("Signed in as {}.", result.summary.display_name),
                    AccountOutcome::Done,
                );
                return;
            }
            let detail = match activated {
                Err(message) => format!("the service did not activate the account: {message}"),
                Ok(()) => "the sign-in could not be kept on disk".to_owned(),
            };
            let message = failure_text(
                "Couldn't finish signing in",
                &detail,
                crate::diagnostics::enabled(),
            );
            shell.roll_back_sign_in(account_id.clone(), result.profile_id, token, message);
        });
    }

    fn roll_back_sign_in(
        self: &Rc<Self>,
        account_id: String,
        profile: Uuid,
        token: u64,
        message: String,
    ) {
        web_profile::discard_staging(profile);
        let generation = self.player.borrow().lease.generation;
        let payload = RequestPayload {
            account_id: Some(account_id),
            generation: Some(generation),
            ..Default::default()
        };
        self.send("accounts.remove", payload, move |shell, answer| {
            let message = match answer {
                Ok(response) => {
                    shell.apply_lease(&response);
                    if let Some(snapshot) = response.payload.and_then(|payload| payload.accounts) {
                        shell.apply_accounts(snapshot, false);
                    }
                    message
                }
                Err(_) => format!("{message} Reopen Settings before you try again."),
            };
            shell.official.bind_profile(shell.active_profile());
            shell.player.borrow_mut().finish_transition(token);
            shell.end_account_operation(&message, AccountOutcome::Failed);
        });
    }

    /// Switches, signs out or removes. The page is rebound only once Rust has confirmed the change,
    /// so a refused change leaves the previous profile as it was.
    fn change_account(
        self: &Rc<Self>,
        account_id: Option<String>,
        target: Option<String>,
        removed: Option<Uuid>,
    ) {
        let command = if removed.is_some() {
            "accounts.remove"
        } else {
            login::activation_command(target.as_deref())
        };
        self.prepare_for_account_change(
            move |shell| {
                shell.clear_account_scoped();
                let (token, generation) = {
                    let mut player = shell.player.borrow_mut();
                    (
                        player.begin_transition(PlaybackTransition::Releasing),
                        player.lease.generation,
                    )
                };
                shell.set_status("Changing account…");
                let payload = RequestPayload {
                    account_id,
                    generation: Some(generation),
                    ..Default::default()
                };
                shell.send(command, payload, move |shell, answer| {
                    if !shell
                        .player
                        .borrow()
                        .is_current(token, PlaybackTransition::Releasing)
                    {
                        return;
                    }
                    shell.player.borrow_mut().finish_transition(token);
                    match answer {
                        Ok(response) => {
                            shell.apply_lease(&response);
                            match response.payload.and_then(|payload| payload.accounts) {
                                Some(snapshot) => shell.apply_accounts(snapshot, false),
                                None => shell.load_accounts(),
                            }
                            shell
                                .official
                                .bind_profile(shell.profile_for(target.as_deref()));
                            // Deleted only after the page has let go of it.
                            if let Some(profile) = removed {
                                web_profile::delete_profile(profile);
                            }
                            shell.end_account_operation(
                                if removed.is_some() {
                                    "Account removed."
                                } else if target.is_none() {
                                    "Signed out."
                                } else {
                                    "Switched accounts."
                                },
                                AccountOutcome::Done,
                            );
                        }
                        Err(error) => {
                            let (_, message) = error.describe();
                            shell.end_account_operation(
                                &failure_text(
                                    "Couldn't switch accounts",
                                    &message,
                                    crate::diagnostics::enabled(),
                                ),
                                AccountOutcome::Failed,
                            );
                        }
                    }
                });
            },
            |shell, message| shell.end_account_operation(&message, AccountOutcome::Failed),
        );
    }

    /// Forgets what played under the previous account, so nothing from one account is shown or
    /// resumed under another.
    fn clear_account_scoped(self: &Rc<Self>) {
        self.personal.bind(None);
        {
            let mut player = self.player.borrow_mut();
            player.queue_command(Command::Reset, &[]);
            player.current = None;
            player.begin_track();
            player.start_pending = false;
            // Nothing is loading: nothing was asked for.
            player.awaiting_start = false;
        }
        self.lyrics.borrow_mut().track_changed();
        self.load_lyrics();
        self.refresh_player();
    }

    /// Redraws once the current signal has returned, for changes that may start from a button on
    /// the very page being redrawn.
    fn render_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(shell) = weak.upgrade() {
                shell.render();
            }
        });
    }

    /// Shows the window, wherever it was — hidden in the background or behind other windows.
    pub fn raise(self: &Rc<Self>) {
        self.window.present();
    }

    /// Ends Goosic. Quitting is explicit; closing the window is not quitting.
    pub fn quit(self: &Rc<Self>) {
        self.save_queue();
        self.discord.clear();
        self.mini_player.window.set_visible(false);
        if let Some(app) = self.window.application() {
            app.quit();
        }
    }

    // MARK: side panels

    pub fn toggle_queue(self: &Rc<Self>) {
        let visible = !self.queue_visible.get();
        self.queue_visible.set(visible);
        if visible {
            self.lyrics.borrow_mut().visible = false;
        }
        self.save_preferences(PreferencesPatch {
            queue_visible: Some(visible),
            ..Default::default()
        });
        self.sync_side_panels();
    }

    /// The side panel's switch chose Lyrics; it shows them in place of Up Next.
    fn show_lyrics(self: &Rc<Self>) {
        if !self.lyrics.borrow().visible {
            self.toggle_lyrics();
        }
    }

    /// The side panel's switch chose Up Next; it shows the queue in place of the lyrics.
    fn show_queue(self: &Rc<Self>) {
        if !self.queue_visible.get() {
            self.toggle_queue();
        }
    }

    pub fn toggle_lyrics(self: &Rc<Self>) {
        let visible = {
            let mut lyrics = self.lyrics.borrow_mut();
            lyrics.visible = !lyrics.visible;
            lyrics.visible
        };
        if visible && self.queue_visible.replace(false) {
            self.save_preferences(PreferencesPatch {
                queue_visible: Some(false),
                ..Default::default()
            });
        }
        self.load_lyrics();
        self.sync_side_panels();
    }

    /// Looks up lyrics for what is playing, if the panel is open and they are not loaded yet.
    fn load_lyrics(self: &Rc<Self>) {
        let request = {
            let player = self.player.borrow();
            self.lyrics
                .borrow_mut()
                .begin(player.current.as_ref(), played_length(&player))
        };
        self.ask_lyrics(request);
    }

    /// Looks the lyrics up again once the recording's real length is known, if it differs.
    fn recheck_lyrics_length(self: &Rc<Self>) {
        let request = {
            let player = self.player.borrow();
            let Some(track) = player.current.as_ref() else {
                return;
            };
            self.lyrics
                .borrow_mut()
                .length_known(track, played_length(&player))
        };
        if request.is_some() {
            self.ask_lyrics(request);
        }
    }

    fn ask_lyrics(self: &Rc<Self>, request: Option<(String, goosic_protocol::LyricsQuery)>) {
        if let Some((requested_for, query)) = request {
            let payload = RequestPayload {
                lyrics: Some(query),
                ..Default::default()
            };
            self.send("lyrics.get", payload, move |shell, answer| {
                let current = shell
                    .player
                    .borrow()
                    .current
                    .as_ref()
                    .map(|track| track.video_id.clone());
                shell
                    .lyrics
                    .borrow_mut()
                    .finish(&requested_for, current.as_deref(), answer);
                // The track may have changed while this was in flight; ask for the new one.
                shell.load_lyrics();
            });
        }
        self.refresh_panels();
    }

    fn sync_side_panels(&self) {
        let queue = self.queue_visible.get();
        let lyrics = self.lyrics.borrow().visible;
        if self.full_open.get() && queue {
            self.full_player.mount_queue(&self.queue_panel.root);
        } else if let Some(panels) = self.side.first_child().and_downcast::<gtk::Box>() {
            if self.queue_panel.root.parent().as_ref() != Some(panels.upcast_ref()) {
                if let Some(parent) = self.queue_panel.root.parent().and_downcast::<gtk::Box>() {
                    parent.remove(&self.queue_panel.root);
                }
                // Under the Lyrics and Up Next switch, which is always the first child.
                panels.insert_child_after(&self.queue_panel.root, Some(&self.panel_switch.root));
                crate::side_panels::set_panel_margins(&self.queue_panel.root);
            }
        }
        self.queue_panel.root.set_visible(queue);
        self.lyrics_panel.root.set_visible(lyrics);
        self.side_glass
            .set_visible((queue || lyrics) && !self.full_open.get());
        self.bar.set_panels(lyrics, queue);
        self.panel_switch.set(lyrics, queue);
        self.full_player.set_panels(lyrics, queue);
        self.apply_layout();
        self.refresh_panels();
    }

    fn refresh_panels(&self) {
        self.keep_clocks();
        let player = self.player.borrow();
        // The queue marks a row only when that row really is what plays.
        let current = player.current.as_ref().and_then(|current| {
            player
                .queue
                .get(player.index)
                .filter(|queued| queued.id == current.id)
                .map(|_| player.index)
        });
        let mini_pane = self.mini_player.visible_pane();
        for (panel, shown) in [
            (&self.queue_panel, self.queue_visible.get()),
            (&self.mini_player.queue, mini_pane == Some(MiniPane::Queue)),
        ] {
            if shown {
                panel.update(&player.queue, current, player.up_next_text());
                panel.set_undo_available(player.can_undo_clear(Instant::now()));
            }
        }
        let lyrics = self.lyrics.borrow();
        let seekable = self.facts.borrow().connected
            && !self.facts.borrow().account_busy
            && player.transition() == PlaybackTransition::Idle
            && is_seekable(player.duration, player.lease.owner, player.advertisement);
        self.lyrics_panel.set_seekable(seekable);
        self.full_player.lyrics.set_seekable(seekable);
        self.mini_player.lyrics.set_seekable(seekable);
        if lyrics.wanted() {
            // During an advertisement the clock is the ad's, not the song's, so nothing is lit.
            let position = if player.advertisement {
                -1.0
            } else {
                player.current_time
            };
            if lyrics.visible {
                self.lyrics_panel.update(&lyrics, position);
                if self.full_open.get() {
                    self.full_player.lyrics.update(&lyrics, position);
                }
            }
            if lyrics.shown_in_mini {
                self.mini_player.lyrics.update(&lyrics, position);
            }
        }
    }

    /// Records what the player reports about itself. Only Debug mode shows it.
    fn set_status(&self, message: &str) {
        self.player.borrow_mut().status = message.to_owned();
        self.refresh_player();
    }

    /// Tells the listener something in the player bar, for a few seconds.
    fn notify(&self, message: &str) {
        let serial = self.notice_serial.get() + 1;
        self.notice_serial.set(serial);
        {
            let mut player = self.player.borrow_mut();
            player.notice = message.to_owned();
            player.status = message.to_owned();
        }
        self.refresh_player();
        let weak = self.me.clone();
        glib::timeout_add_local_once(NOTICE_DURATION, move || {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            if shell.notice_serial.get() == serial {
                shell.player.borrow_mut().notice.clear();
                shell.refresh_player();
            }
        });
    }

    /// Passes the queue's own notices on, keeping its idle remarks to Debug mode.
    fn queue_notice(&self, text: &str) {
        if matches!(text, "Choose a track to begin." | "The queue has finished.") {
            self.set_status(text);
        } else {
            self.notify(text);
        }
    }

    /// Tells the listener something failed, with the technical reason only in Debug mode.
    fn fail(&self, sentence: &str, detail: &str) {
        self.notify(&failure_text(
            sentence,
            detail,
            crate::diagnostics::enabled(),
        ));
    }

    fn refresh_player(&self) {
        self.keep_clocks();
        // A page whose own list starts, pauses or stops redraws its Play button.
        let playing_from = self.player.borrow().playing_from();
        if self.facts.borrow().playing_from != playing_from {
            self.facts.borrow_mut().playing_from = playing_from;
            self.render();
        }
        let loaded = self.official.loaded_video_id().is_some();
        {
            let player = self.player.borrow();
            self.bar.update(&player, loaded);
            ui::set_now_playing(player.current.as_ref().map(|t| t.video_id.as_str()));
            let cancel_end_timer = self.sleep_end_track.borrow().as_ref().is_some_and(|id| {
                player
                    .current
                    .as_ref()
                    .is_none_or(|track| &track.video_id != id)
            });
            if cancel_end_timer {
                self.sleep_end_track.borrow_mut().take();
            }
            // The full player and the Mini Player catch up when they open; updating them while
            // nobody can see them cost a full pass over their widgets on every playback sample.
            if self.full_open.get() {
                self.full_player.update(&player, loaded);
            }
            if self.mini_player.window.is_visible() {
                self.mini_player.update(&player, loaded);
            }
            self.sync_appearance();
            // The full player paints its own opaque artwork field over the whole window, so the
            // page's backdrop under it was never seen, yet GSK still drew it on every frame the
            // field swayed: the full-resolution cover through a blur of 110 pixels, the costliest
            // node in the window, and again inside each glass capsule that sampled it. It now
            // steps aside while the full player is open and is back, already loaded, when it closes.
            self.backdrop.update(
                player.current.as_ref().and_then(|t| t.thumbnail.as_deref()),
                self.facts.borrow().artwork_background
                    && !self.full_open.get()
                    && !self.window.has_css_class("goosic-high-contrast"),
            );
            if player.confirmed && !player.paused && !player.advertisement {
                if let Some(track) = &player.current {
                    self.now_playing.song_started(
                        self.window.application().as_ref(),
                        self.window.is_visible() && self.window.is_active(),
                        &track.video_id,
                        &track.title,
                        &track.secondary_text(),
                    );
                }
            }
            let discord_activity = if player.confirmed && !player.paused && !player.advertisement {
                player.current.as_ref().and_then(|track| {
                    DiscordActivity::from_playback(
                        &track.title,
                        &track.artist,
                        &track.album,
                        track.thumbnail.as_deref(),
                        player.current_time,
                        player.duration,
                    )
                })
            } else {
                None
            };
            self.discord.update(discord_activity);
            let snapshot = player.snapshot();
            self.mpris.update(&snapshot);
            self.status_icon.update(&snapshot);
            // An advertisement is audible too; only a confirmed, unpaused renderer counts.
            self.background
                .set_audible(player.confirmed && !player.paused);
        }
        self.refresh_panels();
        self.glass.invalidate();
    }
}

/// Turns a method into a callback that holds the shell weakly, so no widget's closure keeps the
/// shell alive on its own.
/// The playing recording's length for the lyrics lookup: nothing during an advertisement or
/// before the page has confirmed the song.
fn played_length(player: &Player) -> Option<f64> {
    (player.confirmed && !player.advertisement && player.duration > 0.0).then_some(player.duration)
}

/// What the sidebar says when the playback service is down, with the reason only in Debug mode.
fn service_unavailable(detail: &str) -> String {
    let sentence = "The playback service is unavailable.";
    if crate::diagnostics::enabled() && !detail.trim().is_empty() {
        format!("{sentence}\n{}", detail.trim())
    } else {
        sentence.to_owned()
    }
}

/// Whether an account change went as asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AccountOutcome {
    Done,
    Failed,
}

const ACCOUNTS_AFTER_AD: &str = "You can switch accounts when the ad ends.";

/// How long a notice stays in the player bar.
const NOTICE_DURATION: std::time::Duration = std::time::Duration::from_secs(5);

use crate::diagnostics::failure_text;

fn forward<A: 'static>(weak: &Weak<Shell>, method: fn(&Rc<Shell>, A)) -> impl Fn(A) + 'static {
    let weak = weak.clone();
    move |argument| {
        if let Some(shell) = weak.upgrade() {
            method(&shell, argument);
        }
    }
}

fn forward_unit(weak: &Weak<Shell>, method: fn(&Rc<Shell>)) -> impl Fn() + 'static {
    let weak = weak.clone();
    move || {
        if let Some(shell) = weak.upgrade() {
            method(&shell);
        }
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::*;
    use crate::pages::PageRow;
    use gtk::{gdk, graphene};

    fn settle() {
        let context = glib::MainContext::default();
        let until = Instant::now() + std::time::Duration::from_millis(350);
        while Instant::now() < until {
            while Instant::now() < until && context.pending() {
                context.iteration(false);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn capture_popover(
        popover: &(impl IsA<gtk::Popover> + IsA<gtk::Native> + IsA<gtk::Widget>),
        name: &str,
    ) {
        let Some(directory) = std::env::var_os("GOOSIC_UI_CAPTURE_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let widget = popover.upcast_ref::<gtk::Widget>();
        let (width, height) = (widget.width(), widget.height());
        assert!(width > 0 && height > 0, "{name} is on screen");
        let snapshot = gtk::Snapshot::new();
        let rect = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        snapshot.append_color(&gdk::RGBA::new(0.125, 0.125, 0.125, 1.0), &rect);
        gtk::WidgetPaintable::new(Some(widget)).snapshot(
            &snapshot,
            f64::from(width),
            f64::from(height),
        );
        let node = snapshot.to_node().expect("an open menu renders");
        popover
            .renderer()
            .unwrap()
            .render_texture(&node, Some(&rect))
            .save_to_png(directory.join(format!("{name}.png")))
            .unwrap();
    }

    /// How bright an open menu's middle is, from 0 (black) to 1 (white).
    fn popover_brightness(
        popover: &(impl IsA<gtk::Popover> + IsA<gtk::Native> + IsA<gtk::Widget>),
    ) -> f64 {
        let widget = popover.upcast_ref::<gtk::Widget>();
        let (width, height) = (widget.width(), widget.height());
        assert!(width > 0 && height > 0, "the menu is on screen");
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(widget)).snapshot(
            &snapshot,
            f64::from(width),
            f64::from(height),
        );
        let rect = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        let node = snapshot.to_node().expect("an open menu renders");
        let texture = popover
            .renderer()
            .unwrap()
            .render_texture(&node, Some(&rect));
        let (w, h) = (texture.width() as usize, texture.height() as usize);
        let mut pixels = vec![0u8; w * h * 4];
        texture.download(&mut pixels, w * 4);
        let (mut sum, mut count) = (0.0, 0.0);
        for y in h / 4..h * 3 / 4 {
            for x in w / 4..w * 3 / 4 {
                let at = (y * w + x) * 4;
                let [b, g, r, a] = [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]];
                if a > 200 {
                    sum += (0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b))
                        / 255.0;
                    count += 1.0;
                }
            }
        }
        assert!(count > 0.0, "the menu has an opaque middle");
        sum / count
    }

    fn capture(window: &(impl IsA<gtk::Window> + IsA<gtk::Widget> + IsA<gtk::Native>), name: &str) {
        let Some(directory) = std::env::var_os("GOOSIC_UI_CAPTURE_DIR") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        let child = window.child().unwrap();
        let snapshot = gtk::Snapshot::new();
        // Render at the window's own scale, so a HiDPI capture shows the pixels a HiDPI screen
        // does rather than a 1x downsample.
        let scale = window
            .surface()
            .map(|surface| surface.scale() as f32)
            .unwrap_or(1.0)
            .max(1.0);
        snapshot.scale(scale, scale);
        let base = if window.has_css_class("goosic-high-contrast") {
            gdk::RGBA::new(0.0, 0.0, 0.0, 1.0)
        } else if window.has_css_class("goosic-immersive") {
            gdk::RGBA::new(0.071, 0.071, 0.078, 1.0)
        } else if window.has_css_class("goosic-light") {
            gdk::RGBA::new(0.984, 0.984, 0.992, 1.0)
        } else {
            gdk::RGBA::new(0.125, 0.125, 0.125, 1.0)
        };
        // The mini player's window is clear around its rounded card, so its picture is too.
        let base = if window.has_css_class("goosic-mini-player") {
            gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)
        } else {
            base
        };
        snapshot.append_color(
            &base,
            &graphene::Rect::new(0.0, 0.0, child.width() as f32, child.height() as f32),
        );
        let paintable = gtk::WidgetPaintable::new(Some(&child));
        paintable.snapshot(
            &snapshot,
            f64::from(child.width()),
            f64::from(child.height()),
        );
        let node = snapshot.to_node().expect("a visible window renders");
        let rect = graphene::Rect::new(
            0.0,
            0.0,
            (child.width() as f32 * scale).ceil(),
            (child.height() as f32 * scale).ceil(),
        );
        let texture = window
            .renderer()
            .unwrap()
            .render_texture(&node, Some(&rect));
        texture
            .save_to_png(directory.join(format!("{name}.png")))
            .unwrap();
    }

    fn button_with_tooltip(widget: &gtk::Widget, tooltip: &str) -> Option<gtk::Button> {
        if widget.tooltip_text().as_deref() == Some(tooltip) {
            if let Ok(button) = widget.clone().downcast::<gtk::Button>() {
                return Some(button);
            }
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            if let Some(button) = button_with_tooltip(&widget, tooltip) {
                return Some(button);
            }
            child = widget.next_sibling();
        }
        None
    }

    fn check_volume_geometry(shell: &Rc<Shell>, bar: &PlayerBar, name: &str) {
        let before = bar.root.compute_bounds(&shell.window).unwrap();
        let speaker = button_with_tooltip(bar.root.upcast_ref(), "Volume (Ctrl+M to mute)")
            .expect("volume remains discoverable");
        speaker.emit_clicked();
        settle();
        let after = bar.root.compute_bounds(&shell.window).unwrap();
        assert_eq!(before, after, "volume must not resize or move the player");
        capture(&shell.window, name);
        shell.escape();
        settle();
        assert!(!bar.close_volume(), "Escape already dismissed volume");
        assert_eq!(shell.full_open.get(), name.starts_with("full"));
    }

    #[test]
    #[ignore = "requires a display and isolated XDG directories; never signs in or plays audio"]
    fn desktop_layout_keeps_controls_inside_the_window() {
        gtk::init().unwrap();
        let app = gtk::Application::builder()
            .application_id("io.github.analogicgoose.Goosic.ParityTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gio::Cancellable>).unwrap();
        let remote = "https://i.ytimg.com/vi/parity-fixture/hqdefault.jpg";
        let bytes: Vec<u8> = (0..256 * 256)
            .flat_map(|index| {
                let (x, y) = (index % 256, index / 256);
                [
                    ((x + y) / 2) as u8,
                    (40 + x / 4) as u8,
                    (170 - y / 3) as u8,
                    255,
                ]
            })
            .collect();
        let texture = gdk::MemoryTexture::new(
            256,
            256,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(bytes),
            256 * 4,
        );
        let cache = glib::user_cache_dir().join("goosic/artwork");
        std::fs::create_dir_all(&cache).unwrap();
        texture
            .save_to_png(cache.join(format!(
                "{}.img",
                goosic_shell_support::artwork::cache_key(remote)
            )))
            .unwrap();
        let shell = Shell::start(&app);
        assert!(
            shell.client.is_none(),
            "run with GOOSIC_SERVICE_PATH pointing at a missing fixture path"
        );
        let tracks: Rc<[Track]> = (0..12)
            .map(|index| Track {
                id: format!("fixture-{index}"),
                video_id: format!("fixture-{index}"),
                title: [
                    "Midnight City",
                    "Everything In Its Right Place",
                    "Space Song",
                    "The Less I Know The Better",
                ][index % 4]
                    .into(),
                artist: ["M83", "Radiohead", "Beach House", "Tame Impala"][index % 4].into(),
                subtitle: String::new(),
                album: "A very long album title to exercise ellipsizing".into(),
                artist_id: None,
                album_id: None,
                duration: "4:04".into(),
                explicit: false,
                thumbnail: Some(remote.into()),
            })
            .collect::<Vec<_>>()
            .into();
        {
            let mut player = shell.player.borrow_mut();
            let launch = Command::Launch {
                tracks: tracks.iter().map(queue_track).collect(),
                start: Some(0),
                kind: LaunchKind::Ordered,
                source_title: Some("Fixture".into()),
                source_key: None,
                shuffle: Some(false),
            };
            // The fixture only draws the queue; nothing is loaded.
            player.queue_command(launch, &tracks);
            player.current = Some(tracks[0].clone());
            player.duration = 244.0;
            player.current_time = 62.0;
            player.status = "Playback fixture".into();
        }
        shell.facts.borrow_mut().theme = Theme::Dark;
        theme::apply(Theme::Dark);
        theme::apply_window(&shell.window, Theme::Dark);
        shell.refresh_player();

        let cards = vec![
            goosic_shell_support::catalog::Card {
                id: "vid-1".into(),
                title: "Midnight City (Official Video)".into(),
                subtitle: "Video · M83 · 42M views".into(),
                action: Some(goosic_shell_support::catalog::CardAction::Play(Box::new(
                    tracks[0].clone(),
                ))),
                thumbnail: Some(remote.into()),
            },
            goosic_shell_support::catalog::Card {
                id: "alb-1".into(),
                title: "Hurry Up, We're Dreaming".into(),
                subtitle: "Album · M83".into(),
                action: Some(goosic_shell_support::catalog::CardAction::Show(
                    EntityReference::Album("MPRE1".into()),
                )),
                thumbnail: Some(remote.into()),
            },
            goosic_shell_support::catalog::Card {
                id: "alb-2".into(),
                title: "Kid A".into(),
                subtitle: "Album · Radiohead".into(),
                action: Some(goosic_shell_support::catalog::CardAction::Show(
                    EntityReference::Album("MPRE2".into()),
                )),
                thumbnail: Some(remote.into()),
            },
            goosic_shell_support::catalog::Card {
                id: "art-1".into(),
                title: "Beach House".into(),
                subtitle: "Artist · 12M monthly audience".into(),
                action: Some(goosic_shell_support::catalog::CardAction::Show(
                    EntityReference::Artist("UC1".into()),
                )),
                thumbnail: Some(remote.into()),
            },
            goosic_shell_support::catalog::Card {
                id: "alb-3".into(),
                title: "Currents".into(),
                subtitle: "Album · Tame Impala".into(),
                action: Some(goosic_shell_support::catalog::CardAction::Show(
                    EntityReference::Album("MPRE3".into()),
                )),
                thumbnail: Some(remote.into()),
            },
        ];
        shell.sidebar.set_playlists(&cards[1..4]);
        ui::set_rows(
            &shell.rows,
            vec![
                PageRow::Header {
                    title: "Home".into(),
                    subtitle: String::new(),
                },
                PageRow::CardShelf {
                    title: "Listen again".into(),
                    cards: cards.clone(),
                },
                PageRow::CardShelf {
                    title: "Mixed for you".into(),
                    cards: cards[1..].to_vec(),
                },
                PageRow::ShelfTitle("Quick picks".into()),
                PageRow::TrackShelf(tracks.clone()),
            ],
        );
        shell.window.present();
        settle();
        capture(&shell.window, "home-wide");
        assert!(
            shell.sidebar.root.width() <= 230,
            "a long status must not stretch the sidebar"
        );
        check_volume_geometry(&shell, &shell.bar, "home-volume-wide");
        // Below the docking width the sidebar folds to its icon rail, as on Windows; opened, it
        // lies over the page, Escape folds it again, and growing past the width docks it open.
        shell.window.set_default_size(1000, 780);
        settle();
        shell
            .layout_size
            .set((shell.window.width(), shell.window.height()));
        shell.apply_layout();
        settle();
        assert!(
            shell.sidebar.is_rail(),
            "below 1008 the sidebar is its rail"
        );
        assert!(shell.sidebar.root.width() <= layout::RAIL_WIDTH + 4);
        capture(&shell.window, "home-rail-1000");
        shell.toggle_sidebar();
        settle();
        assert!(!shell.sidebar.is_rail());
        assert_eq!(
            shell.main.margin_start(),
            layout::PANEL_GAP + layout::RAIL_WIDTH,
            "the open panel lies over the page instead of pushing it"
        );
        capture(&shell.window, "home-rail-open-1000");
        shell.escape();
        settle();
        assert!(
            shell.sidebar.is_rail(),
            "Escape folds the panel back to the rail"
        );
        shell.toggle_sidebar();
        settle();
        assert!(shell.overlay_sidebar_open());
        shell.dismiss_overlay_sidebar();
        settle();
        assert!(
            !shell.overlay_sidebar_open() && shell.sidebar.is_rail(),
            "a click on the page folds the panel back to the rail"
        );
        shell.window.set_default_size(1180, 780);
        settle();
        shell
            .layout_size
            .set((shell.window.width(), shell.window.height()));
        shell.apply_layout();
        settle();
        assert!(
            shell.sidebar_open.get() && !shell.sidebar.is_rail(),
            "growing past the breakpoint docks the sidebar open again"
        );
        shell.window.set_default_size(700, 780);
        settle();
        shell
            .layout_size
            .set((shell.window.width(), shell.window.height()));
        shell.apply_layout();
        settle();
        assert!(shell.sidebar.is_rail());
        capture(&shell.window, "home-rail-700");
        shell.window.set_default_size(1180, 780);
        settle();
        shell
            .layout_size
            .set((shell.window.width(), shell.window.height()));
        shell.apply_layout();
        settle();
        shell.toggle_queue();
        settle();
        capture(&shell.window, "queue-wide");
        assert_eq!(
            usize::try_from(shell.queue_panel.row_count()).unwrap(),
            shell.player.borrow().queue.len(),
            "Up Next draws one row per queued song"
        );
        assert!(
            shell.queue_panel.clear_sensitive(),
            "Clear Up Next is offered while songs wait after the one playing"
        );
        assert!(shell.panel_switch.root.is_mapped());
        shell.show_lyrics();
        settle();
        assert!(!shell.queue_visible.get() && shell.lyrics.borrow().visible);
        shell.show_queue();
        settle();
        assert!(shell.queue_visible.get() && !shell.lyrics.borrow().visible);
        shell.toggle_queue();

        // Capture a customised sidebar: Charts and Moods & genres hidden, three pins, and the
        // Edit Sidebar window over it.
        shell.change_sidebar(|prefs| {
            prefs.set_shown("charts", false);
            prefs.set_shown("moodsAndGenres", false);
        });
        shell.toggle_pin(Pin::song(&tracks[0]));
        shell.toggle_pin(crate::sidebar_prefs::Pin {
            thumbnail: cards[1].thumbnail.clone(),
            ..crate::sidebar_prefs::Pin::new("album", "MPfixture", "Saturdays = Youth")
        });
        shell.toggle_pin(crate::sidebar_prefs::Pin::new("artist", "UCfixture", "M83"));
        shell.move_pin(2, -2);
        let names: Vec<_> = shell
            .sidebar_prefs
            .borrow()
            .pins
            .iter()
            .map(|pin| pin.title.clone())
            .collect();
        assert_eq!(names[0], "M83", "Move Up stops at the top");
        assert!(shell.sidebar.pins.is_visible());
        assert_eq!(
            crate::sidebar_prefs::SidebarPrefs::load(),
            *shell.sidebar_prefs.borrow(),
            "the sidebar is saved as it changes"
        );
        settle();
        capture(&shell.window, "sidebar-pins-wide");
        // The rail mirrors the pins by their artwork, as on Windows.
        shell.window.set_default_size(1000, 780);
        settle();
        shell
            .layout_size
            .set((shell.window.width(), shell.window.height()));
        shell.apply_layout();
        settle();
        assert!(shell.sidebar.is_rail() && shell.sidebar.pins.is_visible());
        capture(&shell.window, "sidebar-pins-rail-1000");
        shell.window.set_default_size(1180, 780);
        settle();
        shell
            .layout_size
            .set((shell.window.width(), shell.window.height()));
        shell.apply_layout();
        settle();
        shell.edit_sidebar();
        settle();
        let editor = shell
            .window
            .application()
            .expect("the window belongs to the application")
            .windows()
            .into_iter()
            .find(|window| window.title().as_deref() == Some("Edit Sidebar"))
            .expect("Edit Sidebar opens a window");
        capture(&editor, "edit-sidebar");
        editor.close();
        shell.change_sidebar(|prefs| *prefs = crate::sidebar_prefs::SidebarPrefs::default());
        settle();
        assert!(!shell.sidebar.pins.is_visible());

        // Capture the window's right-click menu and a playlist card's menu
        let root = shell.window.child().unwrap();
        let window_menu = gtk::PopoverMenu::from_model(Some(&shell.window_menu()));
        window_menu.set_parent(&root);
        window_menu.set_autohide(false);
        window_menu.set_has_arrow(false);
        window_menu.set_pointing_to(Some(&gdk::Rectangle::new(420, 120, 1, 1)));
        window_menu.popup();
        settle();
        capture_popover(&window_menu, "window-menu");
        window_menu.popdown();
        window_menu.unparent();
        settle();
        let card_menu = ui::entity_popover(
            &EntityReference::Playlist("VLPLnight".into()),
            "Late Night Drive",
            "Playlist",
            None,
            &shell.sidebar.item_actions(),
        );
        // A second popup does not stay open under Xvfb, so the menu's contents are shown in a
        // window of their own for the picture.
        let card_items = card_menu.child().unwrap();
        card_menu.set_child(None::<&gtk::Widget>);
        let card_window = gtk::Window::builder()
            .title("Playlist menu")
            .default_width(220)
            .child(&card_items)
            .build();
        card_window.add_css_class("goosic-popover");
        card_window.present();
        settle();
        capture(&card_window, "playlist-card-menu");
        card_window.close();
        settle();

        // Capture Search landing page (frosted pill + segmented picker + recent searches + colored Browse cards)
        shell
            .browser
            .borrow_mut()
            .submit_search("M83 Midnight City");
        shell.browser.borrow_mut().submit_search("Beach House");
        shell.browser.borrow_mut().submit_search("");
        shell.search_focus();
        settle();
        capture(&shell.window, "search-wide");

        // Capture Artist Hero page with sampled tint and frosted round actions
        let artist_rows = vec![
            PageRow::Back,
            PageRow::ArtistHero {
                artist_id: "UC1".into(),
                name: "Beach House".into(),
                header: Box::new(goosic_protocol::ArtistHeader {
                    banner: Some(remote.into()),
                    portrait: None,
                    audience: Some("12.4M monthly audience".into()),
                    description: Some("Dream pop duo formed in Baltimore.".into()),
                    subscribers: Some("1.8M".into()),
                }),
                tracks: tracks.clone(),
                playing_here: None,
            },
            PageRow::ShelfTitle("Top Songs".into()),
            PageRow::Track {
                track: Box::new(tracks[2].clone()),
                context: tracks.clone(),
                album_column: false,
                numbered: false,
            },
            PageRow::ShowAll("VLOLAK5uy_every_song".into()),
        ];
        shell.page_toolbar.update(Some(PageMenu::from_rows(
            &EntityReference::Artist("UC1".into()),
            &artist_rows,
            false,
        )));
        ui::set_rows(&shell.rows, artist_rows);
        shell.search_bar.set_visible(false);
        shell.apply_layout();
        settle();
        assert!(shell.page_toolbar.back.is_visible());
        assert!(shell.page_toolbar.trailing.is_visible());
        // The artist's colour lies under the whole window, behind the sidebar's and the side
        // panel's glass, not only under the page's column.
        assert!(shell.content.has_css_class("goosic-artist-backdrop"));
        assert!(shell.scroller.has_css_class("goosic-artist-page"));
        capture(&shell.window, "artist-hero-wide");

        // Capture a playlist whose list continues: its count reads "N+ songs" until it is whole
        let collection_rows = vec![
            PageRow::Back,
            PageRow::CollectionHeader {
                title: "Late Night Drive".into(),
                subtitle: "Playlist · Goosic".into(),
                kind: "Playlist".into(),
                thumbnail: Some(remote.into()),
                tracks: tracks.clone(),
                playlist_id: None,
                has_more: true,
                sort: Some(crate::pages::TrackSort::Album),
                playing_here: Some(false),
                pin: Some(crate::sidebar_prefs::Pin::new(
                    "playlist",
                    "PLfixture",
                    "Late Night Drive",
                )),
            },
            PageRow::Track {
                track: Box::new(tracks[0].clone()),
                context: tracks.clone(),
                album_column: true,
                numbered: false,
            },
            PageRow::Track {
                track: Box::new(tracks[1].clone()),
                context: tracks.clone(),
                album_column: true,
                numbered: false,
            },
            PageRow::Track {
                track: Box::new(tracks[2].clone()),
                context: tracks.clone(),
                album_column: true,
                numbered: false,
            },
            PageRow::More(crate::pages::MoreRow::Available),
        ];
        shell.page_toolbar.update(Some(PageMenu::from_rows(
            &EntityReference::Playlist("VLPLfixture".into()),
            &collection_rows,
            true,
        )));
        ui::set_rows(&shell.rows, collection_rows);
        shell.apply_layout();
        settle();
        assert!(
            !shell.content.has_css_class("goosic-artist-backdrop"),
            "leaving the artist page gives the window back its playing-cover backdrop"
        );
        capture(&shell.window, "collection-more-wide");
        // The page's More menu, shown in a window of its own as the card menu is above.
        let page_menu = shell
            .page_toolbar
            .popover()
            .expect("a page has a More menu");
        let page_items = page_menu.child().unwrap();
        page_menu.set_child(None::<&gtk::Widget>);
        let page_window = gtk::Window::builder()
            .title("Page menu")
            .default_width(220)
            .child(&page_items)
            .build();
        page_window.add_css_class("goosic-popover");
        page_window.present();
        settle();
        capture(&page_window, "page-more-menu");
        page_window.close();

        // An album numbers its songs, marks the one playing and draws hairlines between them.
        let album_rows: Vec<PageRow> = std::iter::once(PageRow::Back)
            .chain(std::iter::once(PageRow::CollectionHeader {
                title: "Hurry Up, We're Dreaming".into(),
                subtitle: "Album · M83 · 2011".into(),
                kind: "Album".into(),
                thumbnail: Some(remote.into()),
                tracks: tracks.clone(),
                playlist_id: None,
                has_more: false,
                sort: None,
                playing_here: None,
                pin: None,
            }))
            .chain(tracks.iter().map(|track| PageRow::Track {
                track: Box::new(track.clone()),
                context: tracks.clone(),
                album_column: false,
                numbered: true,
            }))
            .collect();
        shell.page_toolbar.update(Some(PageMenu::from_rows(
            &EntityReference::Album("MPREfixture".into()),
            &album_rows,
            true,
        )));
        ui::set_now_playing(Some(&tracks[1].video_id));
        ui::set_rows(&shell.rows, album_rows);
        shell.apply_layout();
        settle();
        capture(&shell.window, "album-wide");
        ui::set_now_playing(None);
        shell.page_toolbar.update(None);
        shell.apply_layout();
        settle();

        // The mini player: the card at rest, then with its controls out as a pointer brings them.
        shell.open_mini_player();
        settle();
        assert_eq!(
            shell.mini_player.window.default_height(),
            crate::mini_player::layout::COLLAPSED_HEIGHT,
            "the mini player opens as the card alone"
        );
        capture(&shell.mini_player.window, "mini-player");
        shell.mini_player.set_revealed(true);
        settle();
        capture(&shell.mini_player.window, "mini-player-controls");
        shell.mini_player.show_volume(true);
        settle();
        capture(&shell.mini_player.window, "mini-player-volume");
        shell.mini_player.show_volume(false);
        // Up Next grows the window to show the queue under the transport, and closing it shrinks
        // the window back to the card.
        shell.mini_player.set_pane(Some(MiniPane::Queue));
        settle();
        settle();
        assert_eq!(
            shell.mini_player.window.default_height(),
            crate::mini_player::layout::DEFAULT_EXPANDED_HEIGHT,
            "a pane grows the mini player"
        );
        assert!(shell.mini_player.queue.root.is_visible());
        capture(&shell.mini_player.window, "mini-player-up-next");
        shell.mini_player.set_pane(None);
        settle();
        settle();
        assert_eq!(
            shell.mini_player.window.default_height(),
            crate::mini_player::layout::COLLAPSED_HEIGHT,
            "closing the pane shrinks the mini player back to the card"
        );
        shell.mini_player.set_revealed(false);
        // It stays open, beside the main window, for the Lyrics pane once there are lyrics.

        shell.toggle_full_player();
        settle();
        capture(&shell.window, "full-cover");
        assert!(shell.full_player.root.is_visible());
        assert!(
            shell.official.widget().is_visible(),
            "the renderer stays mapped in full-player mode"
        );
        assert!(shell.content.is_visible());
        shell.toggle_queue();
        settle();
        capture(&shell.window, "full-queue-wide");
        assert!(shell.queue_panel.root.is_mapped());
        assert_ne!(
            shell.queue_panel.root.parent(),
            shell.side.first_child(),
            "the same queue is mounted in the full player"
        );
        shell.window.set_default_size(480, 640);
        settle();
        capture(&shell.window, "full-queue-narrow");
        shell.toggle_queue();
        shell.window.set_default_size(1180, 780);
        settle();
        shell
            .layout_size
            .set((shell.window.width(), shell.window.height()));
        shell.apply_layout();
        shell.lyrics.borrow_mut().visible = true;
        shell.lyrics.borrow_mut().finish(
            &tracks[0].video_id,
            Some(&tracks[0].video_id),
            Ok(ResponseEnvelope::success(
                "lyrics-fixture",
                goosic_protocol::ResponsePayload {
                    lyrics: Some(goosic_protocol::LyricsDocument {
                        source: "Fixture".into(),
                        synced: true,
                        truncated: false,
                        lines: vec![
                            goosic_protocol::LyricsLine {
                                at_ms: 20_000,
                                end_ms: Some(38_000),
                                text: "Waiting in a car".into(),
                                words: vec![],
                            },
                            goosic_protocol::LyricsLine {
                                at_ms: 40_000,
                                end_ms: Some(58_000),
                                text: "Waiting for a ride in the dark".into(),
                                words: vec![],
                            },
                            goosic_protocol::LyricsLine {
                                at_ms: 60_000,
                                end_ms: Some(68_000),
                                text: "The night city grows around us".into(),
                                words: vec![
                                    goosic_protocol::LyricsWord {
                                        at_ms: 60_000,
                                        end_ms: Some(61_000),
                                        text: "The ".into(),
                                    },
                                    goosic_protocol::LyricsWord {
                                        at_ms: 61_000,
                                        end_ms: Some(62_500),
                                        text: "night ".into(),
                                    },
                                    goosic_protocol::LyricsWord {
                                        at_ms: 62_500,
                                        end_ms: Some(64_000),
                                        text: "city ".into(),
                                    },
                                    goosic_protocol::LyricsWord {
                                        at_ms: 64_000,
                                        end_ms: Some(66_000),
                                        text: "grows ".into(),
                                    },
                                    goosic_protocol::LyricsWord {
                                        at_ms: 66_000,
                                        end_ms: Some(68_000),
                                        text: "around us".into(),
                                    },
                                ],
                            },
                            goosic_protocol::LyricsLine {
                                at_ms: 74_000,
                                end_ms: Some(82_000),
                                text: "Look at the horizon glow".into(),
                                words: vec![],
                            },
                            goosic_protocol::LyricsLine {
                                at_ms: 84_000,
                                end_ms: Some(92_000),
                                text: "The city is my church tonight".into(),
                                words: vec![],
                            },
                            goosic_protocol::LyricsLine {
                                at_ms: 94_000,
                                end_ms: Some(102_000),
                                text: "It wraps me in the sparkling twilight".into(),
                                words: vec![],
                            },
                        ],
                    }),
                    ..Default::default()
                },
            )),
        );
        shell.sync_side_panels();
        settle();
        shell.refresh_panels();
        // The followed line's spring scroll moves on each position update, as playback ticks
        // would drive it; let it finish before the picture.
        for _ in 0..12 {
            settle();
            shell.refresh_panels();
        }
        settle();
        capture(&shell.window, "full-lyrics-wide");
        shell.window.set_default_size(480, 640);
        settle();
        capture(&shell.window, "full-lyrics-narrow");
        // The mini player's Lyrics pane shows the same lyrics, timed to the same song.
        shell.mini_player.present();
        settle();
        assert!(shell.mini_player.window.is_mapped());
        shell.mini_player.set_pane(Some(MiniPane::Lyrics));
        assert!(shell.lyrics.borrow().shown_in_mini);
        // As above, let the followed line's scroll settle before the picture.
        for _ in 0..12 {
            settle();
            shell.refresh_panels();
        }
        assert!(shell.mini_player.lyrics.root.is_visible());
        capture(&shell.mini_player.window, "mini-player-lyrics");
        shell.mini_player.set_pane(None);
        shell.mini_player.window.set_visible(false);
        settle();
        assert!(!shell.lyrics.borrow().shown_in_mini);
        shell.close_full_player();
        settle();
        capture(&shell.window, "home-narrow");
        let geometry = shell.bar.root.compute_bounds(&shell.window).unwrap();
        assert!(geometry.x() >= 0.0);
        assert!(
            geometry.x() + geometry.width() <= shell.window.width() as f32 + 1.0,
            "transport escaped the window: {geometry:?}, window {}",
            shell.window.width()
        );
        assert!(
            shell.window.width() <= layout::MIN_WIDTH + 20,
            "the narrow layout must not force a wide window"
        );
        check_volume_geometry(&shell, &shell.bar, "volume-narrow");
        shell.lyrics.borrow_mut().visible = false;
        shell.toggle_queue();
        settle();
        assert_eq!(shell.queue_panel.root.parent(), shell.side.first_child());
        capture(&shell.window, "queue-narrow");
        shell.toggle_queue();
        shell.set_sleep_timer(15);
        assert!(shell.sleep_deadline.get().is_some());
        shell.set_sleep_timer(-1);
        assert!(shell.sleep_deadline.get().is_none());
        assert_eq!(shell.sleep_end_track.borrow().as_deref(), Some("fixture-0"));
        shell.set_sleep_timer(0);
        assert!(shell.sleep_end_track.borrow().is_none());
        shell.search_focus();
        settle();
        capture(&shell.window, "search-narrow");
        assert!(shell.search_bar.is_mapped());
        shell.navigate(Route::Settings);
        settle();
        capture(&shell.window, "settings-narrow");
        shell.set_update_channel(UpdateChannel::Experimental);
        settle();
        for _ in 0..4 {
            // Found again each time: changing the channel redraws the page.
            let reinstall = labelled_descendant(&shell.scroller, "Reinstall Latest…")
                .expect("Updates offers the newest release again");
            let content = shell.scroller.child().expect("settings content");
            let top = reinstall
                .compute_point(&content, &gtk::graphene::Point::new(0.0, 0.0))
                .map_or(0.0, |point| f64::from(point.y()));
            // The point is measured in the viewport, so it already has the scroll taken off.
            let adjustment = shell.scroller.vadjustment();
            adjustment.set_value(adjustment.value() + top - 300.0);
            settle();
        }
        capture(&shell.window, "settings-updates-narrow");
        // A build in a target directory is not offered Launch at login; the capture shows the row
        // an installed copy gets, with the sentence a failed change leaves under it.
        assert_eq!(crate::autostart::state(), None);
        {
            let mut facts = shell.facts.borrow_mut();
            facts.launch_at_login = Some(true);
            facts.launch_at_login_error = Some("Goosic couldn’t change its login item.".into());
        }
        ui::set_settings_tab("playback");
        shell.render();
        settle();
        let login = labelled_descendant(&shell.scroller, "Launch at login")
            .expect("an installed copy offers Launch at login");
        for _ in 0..4 {
            let content = shell.scroller.child().expect("settings content");
            let top = login
                .compute_point(&content, &gtk::graphene::Point::new(0.0, 0.0))
                .map_or(0.0, |point| f64::from(point.y()));
            shell.scroller.vadjustment().set_value(top - 260.0);
            settle();
        }
        capture(&shell.window, "settings-login-narrow");
        {
            let mut facts = shell.facts.borrow_mut();
            facts.launch_at_login = None;
            facts.launch_at_login_error = None;
        }
        shell.set_update_channel(UpdateChannel::Stable);
        shell.scroller.vadjustment().set_value(0.0);
        ui::set_settings_tab("accounts");
        settle();
        capture(&shell.window, "settings-accounts-narrow");
        ui::set_settings_tab("advanced");
        settle();
        capture(&shell.window, "settings-advanced-narrow");
        ui::set_settings_tab("general");
        settle();
        assert!(
            shell.window.width() <= layout::MIN_WIDTH + 20,
            "settings must fit narrow windows"
        );
        shell.facts.borrow_mut().theme = Theme::Light;
        theme::apply(Theme::Light);
        theme::apply_window(&shell.window, Theme::Light);
        shell.apply_layout();
        settle();
        capture(&shell.window, "settings-light-narrow");
        // The Mac's Appearance and Liquid Glass rows sit beside their names on a wide window.
        shell.window.set_default_size(1180, 780);
        shell.navigate(Route::Settings);
        settle();
        shell.scroller.vadjustment().set_value(90.0);
        settle();
        capture(&shell.window, "settings-appearance-light-wide");
        {
            let content = shell.window.child().unwrap();
            let name = labelled_descendant(&content, "Liquid Glass").expect("the Liquid Glass row");
            let slider = descendant_with_class(&content, "goosic-glass-tint-slider")
                .expect("the Liquid Glass slider");
            let name_box = name.compute_bounds(&content).unwrap();
            let slider_box = slider.compute_bounds(&content).unwrap();
            assert!(
                slider_box.x() > name_box.x() + name_box.width(),
                "the slider sits right of its name on a wide window"
            );
            assert!(
                slider_box.x() + slider_box.width() <= shell.window.width() as f32,
                "the slider stays inside the window"
            );
        }
        shell.window.set_default_size(480, 640);
        shell.scroller.vadjustment().set_value(0.0);
        settle();
        // Auto on a dark desktop: GTK's own menus and dialogs come out dark with the window,
        // whatever GTK's theme would pick by itself (here, Xvfb's light default).
        theme::set_system_dark(Some(true));
        shell.set_theme(Theme::System);
        settle();
        assert!(!shell.window.has_css_class("goosic-light"));
        let auto_menu = gtk::PopoverMenu::from_model(Some(&shell.window_menu()));
        auto_menu.set_parent(&shell.window.child().unwrap());
        auto_menu.set_autohide(false);
        auto_menu.set_has_arrow(false);
        auto_menu.set_pointing_to(Some(&gdk::Rectangle::new(240, 120, 1, 1)));
        auto_menu.popup();
        settle();
        capture_popover(&auto_menu, "auto-dark-window-menu");
        assert!(
            popover_brightness(&auto_menu) < 0.4,
            "a menu on Auto follows the dark desktop"
        );
        auto_menu.popdown();
        auto_menu.unparent();
        theme::set_system_dark(Some(false));
        shell.set_theme(Theme::System);
        settle();
        assert!(shell.window.has_css_class("goosic-light"));
        theme::set_system_dark(None);
        shell.set_theme(Theme::Light);
        settle();
        shell.toggle_full_player();
        settle();
        capture(&shell.window, "full-from-light-narrow");
        assert!(shell.window.has_css_class("goosic-immersive"));
        assert!(
            !shell.backdrop.widget.is_visible(),
            "the page's blurred backdrop is not drawn under the full player's opaque field"
        );
        shell.window.add_css_class("goosic-high-contrast");
        shell.refresh_player();
        settle();
        capture(&shell.window, "full-high-contrast-narrow");
        assert!(!shell.backdrop.widget.is_visible());
        shell.window.destroy();
    }

    /// The first widget under `root` with the CSS class `class`.
    fn descendant_with_class(root: &impl IsA<gtk::Widget>, class: &str) -> Option<gtk::Widget> {
        let mut pending = vec![root.clone().upcast::<gtk::Widget>()];
        while let Some(widget) = pending.pop() {
            if widget.has_css_class(class) {
                return Some(widget);
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                pending.push(next);
            }
        }
        None
    }

    /// The first widget under `root` holding a label that starts with `text`.
    fn labelled_descendant(root: &impl IsA<gtk::Widget>, text: &str) -> Option<gtk::Widget> {
        let mut pending = vec![root.clone().upcast::<gtk::Widget>()];
        while let Some(widget) = pending.pop() {
            if widget
                .downcast_ref::<gtk::Label>()
                .is_some_and(|label| label.text().starts_with(text))
            {
                return Some(widget);
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                pending.push(next);
            }
        }
        None
    }
}

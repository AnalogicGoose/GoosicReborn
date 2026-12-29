//! App-lifetime session: owns `ShellState`, `Player`, queue persistence, Discord presence,
//! background playback, and (on Windows and Linux) the system tray icon so closing the main window
//! leaves music playing uninterrupted.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures::channel::mpsc;
use futures::StreamExt;
use goosic_gpui::state::{Order, Place, ShellState};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::discord::Playing;
use goosic_shell_support::media::CommandAvailability;
use goosic_shell_support::navigation::{EntityReference, Route, SearchFilter};
use goosic_shell_support::{ServiceClient, ServiceClientBuilder};
use gpui::{
    px, size, App, AppContext as _, Bounds, Context, Entity, EventEmitter, Global, Pixels,
    Subscription, Task, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowId, WindowKind, WindowOptions,
};

use goosic_gpui_kit::{tokens, Size, Space};

use crate::discord::Presence;
use crate::listening_room::ListeningRoom;
use crate::mini_player::MiniPlayer;
use crate::page::{Choice, OnChoose};
use crate::player::Player;
use crate::preferences::Preferences;
use crate::saved_queue;
use crate::shell::Shell;
use crate::shortcuts::Shortcut;

/// How long after a change the queue is written down.
const QUEUE_SETTLES: Duration = Duration::from_secs(3);
/// How far one press of a key moves the song.
const SKIP: f64 = 10.;

/// The desktop file's name, which is how a Linux desktop finds the icon, groups the windows under
/// one app, and lets one of them be brought to the front. Every window of Goosic carries it.
pub const APP_ID: &str = "io.github.analogicgoose.Goosic";

/// A message `Session` wants the open window's toast to show.
#[derive(Clone, Debug)]
pub struct Notice(pub String);

impl EventEmitter<Notice> for Session {}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Running(Entity<Session>);

impl Global for Running {}

/// A request that only the main window can carry out.
enum Asked {
    Choice(Choice),
    Shortcut(Shortcut),
}

pub struct Session {
    pub state: Entity<ShellState>,
    pub player: Entity<Player>,
    discord: Presence,
    on_air: crate::on_air::Output,
    on_air_account: Option<uuid::Uuid>,
    queue_saved: Option<(u64, Option<u64>, bool)>,
    saving: Option<Task<()>>,
    main: Option<WindowHandle<Shell>>,
    opening_main: bool,
    /// What was asked of the main window while there was none, for the one that is opening.
    asked_of_main: Option<Asked>,
    mini: Option<WindowHandle<MiniPlayer>>,
    mini_opening: bool,
    listening_room: Option<WindowHandle<ListeningRoom>>,
    listening_room_opening: bool,
    last_bounds: Option<WindowBounds>,
    quitting: bool,
    demo_started: bool,
    #[cfg(target_os = "macos")]
    menu_bar: Option<crate::menu_bar::Shown>,
    #[cfg(not(target_os = "macos"))]
    tray: Option<crate::tray::Tray>,
    #[cfg(not(target_os = "macos"))]
    tray_events: mpsc::UnboundedSender<crate::tray::TrayEvent>,
    _subscriptions: Vec<Subscription>,
}

/// Development only: a sidebar page by name, `album:`, `playlist:`, `artist:` and `category:` with
/// an id, or `search:` with a query.
fn start_place(raw: &str) -> Option<Place> {
    let Some((kind, id)) = raw.split_once(':') else {
        return Route::from_raw(raw).map(Place::Route);
    };
    let id = id.to_owned();
    let entity = match kind {
        "album" => EntityReference::Album(id),
        "playlist" => EntityReference::Playlist(id),
        "artist" => EntityReference::Artist(id),
        "category" => EntityReference::Category(id),
        "search" => {
            return Some(Place::Search {
                query: id,
                filter: SearchFilter::All,
            })
        }
        _ => return None,
    };
    Some(Place::Entity {
        entity,
        title: String::new(),
    })
}

fn keeps_running_on_close(
    quitting: bool,
    close_to_tray: bool,
    tray_available: bool,
    require_tray: bool,
) -> bool {
    !quitting && close_to_tray && (!require_tray || tray_available)
}

impl Session {
    pub fn running(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<Running>().map(|running| running.0.clone())
    }

    pub fn start(cx: &mut App) -> Entity<Self> {
        let client: Option<Arc<ServiceClient>> = ServiceClientBuilder::new(crate::paths::service())
            .request_id_prefix("gpui")
            .spawn()
            .ok()
            .map(Arc::new);
        let state = cx.new(|cx| match client.clone() {
            Some(client) => ShellState::connected(client, cx),
            None => ShellState::default(),
        });
        let player = cx.new(|cx| Player::new(client, state.clone(), cx));
        let first = std::env::var("GOOSIC_START_ROUTE")
            .ok()
            .and_then(|raw| start_place(&raw));
        state.update(cx, |state, cx| {
            state.start(first, saved_queue::load());
            cx.notify();
        });

        #[cfg(not(target_os = "macos"))]
        let (tray_events, mut tray_rx) = mpsc::unbounded();

        let on_air = crate::on_air::Output::start(cx);
        let entity = cx.new(|cx: &mut Context<Self>| {
            let mut subscriptions = vec![
                cx.observe(&state, |session, _, cx| session.state_changed(cx)),
                cx.observe(&player, |session, _, cx| {
                    session.tell_discord(cx);
                    session.refresh_on_air(cx);
                    #[cfg(target_os = "macos")]
                    session.refresh_menu_bar(cx);
                    #[cfg(not(target_os = "macos"))]
                    session.refresh_tray(cx);
                }),
                // The Discord switch counts for the song that is already playing.
                cx.observe_global::<crate::preferences::Kept>(|session, cx| {
                    session.tell_discord(cx);
                    #[cfg(not(target_os = "macos"))]
                    session.sync_tray(cx);
                }),
                cx.observe_global::<crate::updater::Updates>(|_, cx: &mut Context<Self>| {
                    if let Some(news) = crate::updater::Updates::take_news(cx) {
                        cx.emit(Notice(news));
                    }
                }),
                cx.on_app_quit(|session, cx| {
                    session.on_air.finish(cx);
                    session.save_queue(cx);
                    crate::files::finish();
                    #[cfg(not(target_os = "macos"))]
                    {
                        session.tray = None;
                    }
                    async {}
                }),
            ];

            let weak = cx.entity().downgrade();
            subscriptions.push(cx.on_window_closed(move |cx, closed| {
                let _ = weak.update(cx, |session, cx| session.window_closed(closed, cx));
            }));

            let mut session = Self {
                state: state.clone(),
                player: player.clone(),
                discord: Presence::default(),
                on_air,
                on_air_account: None,
                queue_saved: None,
                saving: None,
                main: None,
                opening_main: false,
                asked_of_main: None,
                mini: None,
                mini_opening: false,
                listening_room: None,
                listening_room_opening: false,
                last_bounds: None,
                quitting: false,
                demo_started: false,
                #[cfg(target_os = "macos")]
                menu_bar: None,
                #[cfg(not(target_os = "macos"))]
                tray: None,
                #[cfg(not(target_os = "macos"))]
                tray_events,
                _subscriptions: subscriptions,
            };
            #[cfg(target_os = "macos")]
            session.join_the_mac(cx);
            #[cfg(not(target_os = "macos"))]
            session.sync_tray(cx);
            session
        });

        #[cfg(not(target_os = "macos"))]
        {
            let session = entity.downgrade();
            cx.spawn(async move |cx| {
                while let Some(event) = tray_rx.next().await {
                    if session
                        .update(cx, |session, cx| session.handle_tray(event, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }

        cx.set_global(Running(entity.clone()));
        entity
    }

    pub fn remember_bounds(&mut self, bounds: WindowBounds) {
        self.last_bounds = Some(bounds);
    }

    pub fn quit(&mut self, cx: &mut Context<Self>) {
        self.quitting = true;
        self.save_queue(cx);
        #[cfg(not(target_os = "macos"))]
        {
            self.tray = None;
        }
        cx.quit();
    }

    fn window_closed(&mut self, closed: WindowId, cx: &mut Context<Self>) {
        if self
            .listening_room
            .is_some_and(|room| room.window_id() == closed)
        {
            self.listening_room = None;
        }
        if self.mini.is_some_and(|mini| mini.window_id() == closed) {
            self.mini = None;
        }
        if self.main.is_some_and(|main| main.window_id() == closed) {
            crate::backgrounds::Backgrounds::dismiss_open_preview(cx);
            self.main = None;
            #[cfg(target_os = "macos")]
            let keep = false;
            #[cfg(not(target_os = "macos"))]
            let keep = keeps_running_on_close(
                self.quitting,
                Preferences::get(cx).close_to_tray,
                self.tray.is_some(),
                cfg!(windows),
            );
            if !keep {
                self.quit(cx);
            }
        }
    }

    pub fn open_or_focus_main(&mut self, cx: &mut Context<Self>) {
        if let Some(main) = &self.main {
            let shown = main.update(cx, |_, window, cx| {
                #[cfg(target_os = "macos")]
                crate::mac::bring_back(window, cx);
                #[cfg(not(target_os = "macos"))]
                {
                    window.activate_window();
                    cx.activate(true);
                }
            });
            if shown.is_ok() {
                self.asked_of_main = None;
                return;
            }
            self.main = None;
        }
        if std::mem::replace(&mut self.opening_main, true) {
            return;
        }

        let bounds = self.last_bounds.unwrap_or_else(|| {
            let (width, height) = std::env::var("GOOSIC_WINDOW")
                .ok()
                .and_then(|text| {
                    let (width, height) = text.split_once('x')?;
                    Some((width.parse().ok()?, height.parse().ok()?))
                })
                .unwrap_or((1280., 800.));
            WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx))
        });

        let session = cx.entity().clone();
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                // No title bar of the system's: `frame` has what replaces it. The point is
                // where the Mac's own window keeps its three buttons.
                titlebar: Some(TitlebarOptions {
                    title: Some("Goosic".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(gpui::point(px(19.), px(19.))),
                }),
                app_id: Some(APP_ID.into()),
                window_decorations: Some(gpui::WindowDecorations::Client),
                window_min_size: Some(size(Size::WINDOW_MIN_WIDTH, Size::WINDOW_MIN_HEIGHT)),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| Shell::new(session, window, cx)),
        );

        let start_demo = !self.demo_started;
        self.demo_started = true;
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |session, cx| {
                session.opening_main = false;
                match opened {
                    Ok(window) => {
                        session.main = Some(window);
                        #[cfg(not(target_os = "macos"))]
                        {
                            let _ = window.update(cx, |_, window, _| window.activate_window());
                            cx.activate(true);
                        }
                        if let Some(asked) = session.asked_of_main.take() {
                            let _ = window.update(cx, |shell, window, cx| match asked {
                                Asked::Choice(choice) => shell.choose(choice, window, cx),
                                Asked::Shortcut(pressed) => shell.press(pressed, window, cx),
                            });
                        }
                        if start_demo {
                            session.start_demo_song(cx);
                        }
                    }
                    Err(error) => {
                        log::error!("the window did not open: {error}");
                        session.asked_of_main = None;
                        if session.main.is_none() {
                            session.quit(cx);
                        }
                    }
                }
            });
        })
        .detach();
    }

    /// Development only: a station from one song, to exercise the player end to end.
    fn start_demo_song(&self, cx: &mut Context<Self>) {
        let Ok(video_id) = std::env::var("GOOSIC_DEMO_SONG") else {
            return;
        };
        let song = Track {
            id: video_id.clone(),
            video_id,
            title: "Demo song".into(),
            subtitle: "Development playback check".into(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        };
        self.state.update(cx, |state, cx| {
            state.play_from_shelf(song);
            cx.notify();
        });
    }

    pub fn open_mini(&mut self, anchor: Option<Bounds<Pixels>>, cx: &mut Context<Self>) {
        if let Some(mini) = &self.mini {
            let shown = mini.update(cx, |_, window, _| window.activate_window());
            if shown.is_ok() {
                return;
            }
            self.mini = None;
        }
        if std::mem::replace(&mut self.mini_opening, true) {
            return;
        }

        let session = cx.entity().downgrade();
        let choose: OnChoose = Rc::new(move |choice, _, cx| {
            let _ = session.update(cx, |session, cx| session.choose_from_mini(choice, cx));
        });

        let mini_size = crate::mini_player::opening_size(Preferences::get(cx).mini_large_artwork);
        let bounds = if let Some(area) = anchor {
            let at = gpui::point(
                area.right() - mini_size.width - Space::XL,
                area.top() + Space::XL * 2.,
            );
            Bounds::new(at, mini_size)
        } else {
            Bounds::centered(None, mini_size, cx)
        };
        let options = mini_window(bounds);

        let (state, player) = (self.state.clone(), self.player.clone());
        let opening = cx.open_window(options, |window, cx| {
            cx.new(|cx| MiniPlayer::new(state, player, choose, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |session, cx| {
                session.mini_opening = false;
                match opened {
                    Ok(mini) => session.mini = Some(mini),
                    Err(error) => {
                        log::warn!("the mini player did not open: {error}");
                        cx.emit(Notice("The mini player didn't open.".into()));
                    }
                }
            });
        })
        .detach();
    }

    /// A normal movable window, never an independent player. No monitor selection or
    /// forced fullscreen until the native multi-monitor behaviour has been verified.
    pub fn open_listening_room(&mut self, cx: &mut Context<Self>) {
        let scope = self.state.read(cx).inbox_profile();
        if let Some(room) = self.listening_room {
            if room
                .update(cx, |room, window, cx| {
                    // Opening again is an explicit choice to show this confirmed profile.
                    room.present(scope, cx);
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.listening_room = None;
        }
        if std::mem::replace(&mut self.listening_room_opening, true) {
            return;
        }
        let (state, player) = (self.state.clone(), self.player.clone());
        let bounds = Bounds::centered(None, size(px(720.), px(560.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Goosic Listening Room".into()),
                ..Default::default()
            }),
            app_id: Some(APP_ID.into()),
            window_min_size: Some(size(px(360.), px(360.))),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| ListeningRoom::new(state, player, scope, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |session, cx| {
                session.listening_room_opening = false;
                match opened {
                    Ok(room) => session.listening_room = Some(room),
                    Err(error) => {
                        log::warn!("the listening room did not open: {error}");
                        cx.emit(Notice("The listening room didn't open.".into()));
                    }
                }
            });
        })
        .detach();
    }

    fn choose_from_mini(&mut self, choice: Choice, cx: &mut Context<Self>) {
        match choice {
            Choice::ShowMain => self.open_or_focus_main(cx),
            Choice::ListeningRoom => self.open_listening_room(cx),
            #[cfg(not(target_os = "macos"))]
            Choice::Quit => self.quit(cx),
            // It is already open, and the main window would ask this session for it while the
            // session is busy here.
            Choice::Shortcut(Shortcut::MiniPlayer) => {}
            Choice::Shortcut(pressed) => {
                if let Some(main) = &self.main {
                    let ok = main.update(cx, |shell, window, cx| {
                        if !pressed.shows_the_window() {
                            shell.press(pressed, window, cx);
                            return;
                        }
                        #[cfg(target_os = "macos")]
                        crate::mac::bring_back(window, cx);
                        #[cfg(not(target_os = "macos"))]
                        {
                            window.activate_window();
                            cx.activate(true);
                        }
                        shell.press(pressed, window, cx);
                    });
                    if ok.is_ok() {
                        return;
                    }
                }
                if !pressed.shows_the_window() && self.handle_playback_shortcut(pressed, cx) {
                    return;
                }
                self.asked_of_main = Some(Asked::Shortcut(pressed));
                self.open_or_focus_main(cx);
            }
            other => {
                let needs_main = !matches!(
                    other,
                    Choice::Toggle
                        | Choice::Station(_)
                        | Choice::Row(_)
                        | Choice::PlayPage
                        | Choice::ShufflePage
                        | Choice::Save(_)
                        | Choice::Subscribe(_)
                );
                let mut other = Some(other);
                if let Some(main) = &self.main {
                    let ok = main.update(cx, |shell, window, cx| {
                        if needs_main {
                            #[cfg(target_os = "macos")]
                            crate::mac::bring_back(window, cx);
                            #[cfg(not(target_os = "macos"))]
                            {
                                window.activate_window();
                                cx.activate(true);
                            }
                        }
                        if let Some(other) = other.take() {
                            shell.choose(other, window, cx);
                        }
                    });
                    if ok.is_ok() {
                        return;
                    }
                }
                if needs_main {
                    self.asked_of_main = other.map(Asked::Choice);
                    self.open_or_focus_main(cx);
                }
            }
        }
    }

    fn handle_playback_shortcut(&mut self, pressed: Shortcut, cx: &mut Context<Self>) -> bool {
        let at = self.player.read(cx).position();
        match pressed {
            Shortcut::Toggle => {
                if self.player.read(cx).can_toggle() {
                    self.player.update(cx, |player, cx| player.toggle(cx));
                }
            }
            Shortcut::Next => self.state.update(cx, |state, cx| {
                state.move_track(true, false, at);
                cx.notify();
            }),
            Shortcut::Previous => self.state.update(cx, |state, cx| {
                state.move_track(false, false, at);
                cx.notify();
            }),
            Shortcut::Forward => self
                .player
                .update(cx, |player, cx| player.seek(at + SKIP, cx)),
            Shortcut::Backward => self
                .player
                .update(cx, |player, cx| player.seek((at - SKIP).max(0.), cx)),
            Shortcut::Louder | Shortcut::Quieter => {
                let by = f64::from(tokens::VOLUME_STEP);
                let by = if pressed == Shortcut::Louder { by } else { -by };
                self.player
                    .update(cx, |player, cx| player.nudge_volume(by, cx));
            }
            Shortcut::Mute => self.player.update(cx, |player, cx| player.toggle_mute(cx)),
            Shortcut::Shuffle => self.state.update(cx, |state, cx| {
                state.toggle_shuffle();
                cx.notify();
            }),
            Shortcut::Repeat => self.state.update(cx, |state, cx| {
                state.cycle_repeat();
                cx.notify();
            }),
            Shortcut::Like => {
                if let Some(song) = self.player.read(cx).song.clone() {
                    self.state.update(cx, |state, cx| {
                        let _ = state
                            .toggle_rating(&song, goosic_gpui::web_host::protocol::Rating::Like);
                        cx.notify();
                    });
                }
            }
            _ => return false,
        }
        true
    }

    fn state_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_on_air(cx);
        let volume = self
            .state
            .read(cx)
            .settings
            .as_ref()
            .map(|s| (s.volume, s.muted));
        if let Some((gain, muted)) = volume {
            self.player
                .update(cx, |player, cx| player.adopt_volume(gain, muted, cx));
        }
        for order in self.state.update(cx, |state, _| state.take_orders()) {
            match order {
                Order::Play(track) => self.player.update(cx, |player, cx| player.play(track, cx)),
                Order::SeekToStart => self.player.update(cx, |player, cx| player.restart(cx)),
                Order::StopForSleep => self.player.update(cx, |player, cx| player.pause(cx)),
                Order::Quiet => self.player.update(cx, |player, cx| player.quiet(cx)),
                Order::Host(command) => {
                    // This event is emitted only once removal/renewal of the old profile is
                    // confirmed. An ordinary account switch must keep its shortcuts.
                    if let goosic_gpui::web_host::protocol::Command::Erase { webkit_profile_id } =
                        &command
                    {
                        if let Ok(owner) = uuid::Uuid::parse_str(webkit_profile_id) {
                            if !crate::preferences::Preferences::get(cx)
                                .sidebar_playlist_pins
                                .list(owner)
                                .is_empty()
                            {
                                crate::preferences::Preferences::change(cx, |p| {
                                    p.sidebar_playlist_pins.clear(owner)
                                });
                            }
                        }
                    }
                    self.player.update(cx, |player, _| player.tell(command))
                }
                Order::Say(text) => cx.emit(Notice(text)),
            }
        }
        // A queue put back at launch shows its song before anything plays.
        let current = self.state.read(cx).current_track().cloned();
        self.player
            .update(cx, |player, cx| player.show(current.as_ref(), cx));

        {
            // Settings that cannot be read must not leave this copy without the update that may
            // mend them.
            let state = self.state.read(cx);
            let channel = state
                .settings
                .as_ref()
                .map(|kept| kept.update_channel.as_str());
            if let Some(channel) = channel.or(state.settings_failed.then_some("stable")) {
                #[cfg(target_os = "macos")]
                crate::mac::follow_updates(channel);
                #[cfg(not(target_os = "macos"))]
                {
                    let channel = goosic_shell_support::updates::UpdateChannel::parse(channel);
                    crate::updater::follow(channel, cx);
                }
            }
            #[cfg(target_os = "macos")]
            self.refresh_menu_bar(cx);
            #[cfg(not(target_os = "macos"))]
            self.refresh_tray(cx);
        }

        let version = self.state.read(cx).queue_version();
        if version != self.queue_saved {
            self.queue_saved = version;
            self.saving = version.map(|_| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(QUEUE_SETTLES).await;
                    let _ = this.update(cx, |session, cx| session.save_queue(cx));
                })
            });
        }
    }

    pub fn save_queue(&self, cx: &App) {
        if let Some(queue) = self.state.read(cx).queue_to_save() {
            saved_queue::save(queue.as_deref());
        }
    }

    /// Says what plays on the listener's Discord profile, while they have that turned on.
    pub fn tell_discord(&mut self, cx: &mut Context<Self>) {
        let player = self.player.read(cx);
        let heard = player.progress.is_some_and(|now| !now.advertisement);
        let on = Preferences::get(cx).discord_status && heard && player.is_playing();
        let playing = player.song.as_ref().filter(|_| on).map(|track| Playing {
            track,
            position: player.position(),
            duration: player.duration(),
        });
        self.discord.show(playing);
    }

    /// Session-only permission belongs to the currently confirmed WebView profile, not the
    /// reusable local account slot. A missing or refreshing scope grants no permission.
    fn on_air_scope(&self, cx: &App) -> Option<uuid::Uuid> {
        if self.quitting {
            return None;
        }
        self.state.read(cx).inbox_profile()
    }

    fn on_air_caption(&self, cx: &App) -> String {
        self.player.read(cx).on_air_caption(cx)
    }

    pub fn set_on_air(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let scope = enabled.then(|| self.on_air_scope(cx)).flatten();
        self.on_air_account = scope;
        let caption = if scope.is_some() {
            self.on_air_caption(cx)
        } else {
            String::new()
        };
        self.on_air.set_enabled(scope.is_some(), caption, cx);
    }

    fn refresh_on_air(&mut self, cx: &mut Context<Self>) {
        let scope = self.on_air_scope(cx);
        let allowed = scope.is_some() && scope == self.on_air_account;
        if !allowed {
            self.on_air_account = None;
        }
        let caption = if allowed && cx.global::<crate::on_air::View>().enabled {
            self.on_air_caption(cx)
        } else {
            String::new()
        };
        self.on_air.sync(allowed, caption, cx);
    }

    #[cfg(not(target_os = "macos"))]
    fn tray_shown(&self, cx: &App) -> crate::tray::Shown {
        let player = self.player.read(cx);
        let snapshot = player.snapshot(cx);
        crate::tray::Shown::from_snapshot(&snapshot, player.can_start_restored())
    }

    #[cfg(not(target_os = "macos"))]
    fn sync_tray(&mut self, cx: &mut Context<Self>) {
        let wanted = Preferences::get(cx).close_to_tray;
        if wanted && self.tray.is_none() {
            let initial = self.tray_shown(cx);
            self.tray = crate::tray::Tray::start(self.tray_events.clone(), initial);
        } else if !wanted && self.tray.is_some() {
            self.tray = None;
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn refresh_tray(&self, cx: &App) {
        if let Some(tray) = &self.tray {
            tray.update(self.tray_shown(cx));
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn handle_tray(&mut self, event: crate::tray::TrayEvent, cx: &mut Context<Self>) {
        use crate::tray::TrayEvent;
        match event {
            TrayEvent::Open => self.open_or_focus_main(cx),
            TrayEvent::TogglePause => {
                let (can_toggle, can_start) = {
                    let player = self.player.read(cx);
                    let can = CommandAvailability::from_snapshot(&player.snapshot(cx));
                    (can.toggle_play_pause, player.can_start_restored())
                };
                if can_toggle || can_start {
                    self.player.update(cx, |player, cx| player.toggle(cx));
                }
            }
            TrayEvent::Next | TrayEvent::Previous => {
                let forward = matches!(event, TrayEvent::Next);
                let (can, position) = {
                    let player = self.player.read(cx);
                    let can = CommandAvailability::from_snapshot(&player.snapshot(cx));
                    (can, player.position())
                };
                let allowed = if forward { can.next } else { can.previous };
                if allowed && !self.state.read(cx).account_busy() {
                    self.state.update(cx, |state, cx| {
                        state.move_track(forward, false, position);
                        cx.notify();
                    });
                }
            }
            TrayEvent::Quit => self.quit(cx),
        }
    }

    /// What only the Mac asks of an app: sleep watching and the menu bar.
    #[cfg(target_os = "macos")]
    fn join_the_mac(&mut self, cx: &mut Context<Self>) {
        let session = cx.entity().downgrade();
        let app: &mut App = cx;
        app.on_action(move |press: &crate::menu_bar::Press, cx: &mut App| {
            let pressed = press.0;
            let session = session.clone();
            // The window that heard the key is busy with it until this returns.
            cx.defer(move |cx| press_in_main(&session, pressed, cx));
        });

        let mut slept = crate::mac::watch_sleep();
        let player = self.player.downgrade();
        cx.spawn(async move |_, cx| {
            while let Some(sleeping) = slept.next().await {
                let told = player.update(cx, |player, cx| match sleeping {
                    true => player.sleeping(cx),
                    false => player.woke(),
                });
                if told.is_err() {
                    break;
                }
            }
        })
        .detach();
        self.refresh_menu_bar(cx);
    }

    /// Rebuilds the menu bar when a title or a tick in it has changed.
    #[cfg(target_os = "macos")]
    fn refresh_menu_bar(&mut self, cx: &mut Context<Self>) {
        let player = self.player.read(cx);
        let state = self.state.read(cx);
        let queue = state.queue_controls();
        let song = player.song.as_ref();
        let shown = crate::menu_bar::Shown {
            playing: player.is_playing() || player.is_loading(),
            can_toggle: player.can_toggle(),
            can_skip: queue.len != 0 && state.can_change_track(),
            has_song: song.is_some(),
            can_like: song.is_some() && state.signed_in(),
            liked: song.is_some_and(|song| {
                state.rating_of(&song.video_id) == goosic_gpui::web_host::protocol::Rating::Like
            }),
            shuffle: queue.shuffle,
            repeat: queue.repeat,
        };
        if self.menu_bar.as_ref() != Some(&shown) {
            crate::menu_bar::show(&shown, cx);
            self.menu_bar = Some(shown);
        }
    }
}

/// How the mini player's window opens, over `bounds`. It opens see-through, which a Windows window
/// has to be from the start, and [`MiniPlayer`] makes it solid when it has to be.
fn mini_window(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Goosic Mini Player".into()),
            appears_transparent: true,
            // In the middle of the card's header, where they come out with its controls.
            traffic_light_position: Some(gpui::point(Space::L, px(23.))),
        }),
        // Without it, a Linux desktop shows the mini player as an app of its own, with no icon,
        // and on Wayland pressing the mini player's button again cannot bring it to the front.
        app_id: Some(APP_ID.into()),
        window_decorations: Some(gpui::WindowDecorations::Client),
        window_min_size: Some(gpui::size(px(280.), Size::MINI_PLAYER_HEIGHT)),
        kind: WindowKind::Floating,
        // Its band moves it (`frame::drag_band`). AppKit would hold back every press on the controls
        // beside the window buttons, and take one that slipped, or the volume's slider, for a drag
        // of the title bar.
        app_owns_titlebar_drag: true,
        window_background: WindowBackgroundAppearance::Blurred,
        ..Default::default()
    }
}

/// Does what the menu bar asks in the main window. The session is let go of first: the window asks
/// it back for some of these, such as the mini player, and it cannot be updated twice at once.
#[cfg(any(target_os = "macos", test))]
fn press_in_main(session: &gpui::WeakEntity<Session>, pressed: Shortcut, cx: &mut App) {
    let Ok(Some(main)) = session.read_with(cx, |session, _| session.main) else {
        return;
    };
    let _ = main.update(cx, |shell, window, cx| {
        #[cfg(target_os = "macos")]
        if pressed.shows_the_window() {
            crate::mac::bring_back(window, cx);
        }
        shell.press(pressed, window, cx);
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::player::Progress;

    #[test]
    fn background_policy_checks_quitting_preference_and_tray() {
        assert!(!keeps_running_on_close(true, true, true, true));
        assert!(!keeps_running_on_close(false, false, true, true));
        assert!(!keeps_running_on_close(false, true, false, true));
        assert!(keeps_running_on_close(false, true, true, true));
        assert!(keeps_running_on_close(false, true, false, false));
    }

    /// A session with no service or web host behind it.
    fn start(cx: &mut TestAppContext) -> Entity<Session> {
        std::env::set_var("GOOSIC_SERVICE_PATH", "/nowhere/goosic-service");
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            crate::artwork::install(cx);
            crate::updater::install(cx);
            goosic_gpui_kit::init(cx);
            Preferences::hold(cx);
            cx.set_global(goosic_gpui_kit::Theme::new(false));
        });
        cx.update(Session::start)
    }

    fn song(id: &str) -> Track {
        Track {
            id: id.into(),
            video_id: id.into(),
            title: id.into(),
            subtitle: String::new(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        }
    }

    #[gpui::test]
    fn on_air_follows_accepted_playback_and_does_not_follow_an_account(cx: &mut TestAppContext) {
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot};
        use std::{fs, thread, time::Instant};

        let folder =
            std::env::temp_dir().join(format!("goosic-session-on-air-{}", uuid::Uuid::new_v4()));
        let file = folder.join("now-playing.txt");
        fs::create_dir_all(&folder).unwrap();
        fs::write(&file, "Old session").unwrap();

        let session = start(cx);
        let (state, player) = session.update(cx, |session, cx| {
            session.on_air = crate::on_air::Output::at(Some(file.clone()), cx);
            (session.state.clone(), session.player.clone())
        });
        let wait_for = |cx: &mut TestAppContext, expected: &str| {
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                session.update(cx, |session, cx| session.on_air.drain_reports(cx));
                let acknowledged = cx.read(|cx| {
                    let view = cx.global::<crate::on_air::View>();
                    !view.pending && !view.failed && view.written == expected
                });
                if acknowledged && fs::read_to_string(&file).ok().as_deref() == Some(expected) {
                    break;
                }
                assert!(
                    Instant::now() < until,
                    "the output did not reach the requested state"
                );
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait_for(cx, "");
        state.update(cx, |state, cx| {
            state.accounts = Some(AccountsSnapshot::default());
            state.accounts_failed = false;
            cx.notify();
        });
        // Known account metadata alone is not a confirmed WebView scope.
        session.update(cx, |session, cx| session.set_on_air(true, cx));
        wait_for(cx, "");
        assert!(!cx.read(|cx| cx.global::<crate::on_air::View>().enabled));
        state.update(cx, |state, cx| {
            state.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            cx.notify();
        });
        let mut track = song("synthetic-id");
        track.title = "Evening Water".into();
        track.artist = "The Harbor Lights".into();
        player.update(cx, |player, cx| {
            player.show(Some(&track), cx);
            player.accept(1, Progress::at("playing", 1.), cx);
        });
        cx.run_until_parked();
        // Merely listening must not turn on the file.
        wait_for(cx, "");
        session.update(cx, |session, cx| session.set_on_air(true, cx));
        wait_for(cx, "Evening Water · The Harbor Lights");
        let send = |cx: &mut TestAppContext, sequence, progress| {
            player.update(cx, |player, cx| player.accept(sequence, progress, cx));
            cx.run_until_parked();
        };
        send(cx, 2, Progress::at("paused", 2.));
        wait_for(cx, "");
        // An old playing sample does not restore a title after the accepted pause.
        send(cx, 1, Progress::at("playing", 1.));
        wait_for(cx, "");
        send(cx, 3, Progress::at("playing", 3.));
        wait_for(cx, "Evening Water · The Harbor Lights");
        let mut advertisement = Progress::at("playing", 4.);
        advertisement.advertisement = true;
        send(cx, 4, advertisement);
        wait_for(cx, "");
        send(cx, 5, Progress::at("playing", 5.));
        wait_for(cx, "Evening Water · The Harbor Lights");
        // The Player may still hold a progress sample when ShellState has invalidated the lease.
        state.update(cx, |state, cx| {
            state.player = None;
            cx.notify();
        });
        wait_for(cx, "");
        assert!(cx.read(|cx| cx.global::<crate::on_air::View>().enabled));
        send(cx, 6, Progress::at("playing", 6.));
        wait_for(cx, "Evening Water · The Harbor Lights");
        session.update(cx, |session, cx| session.set_on_air(false, cx));
        wait_for(cx, "");
        session.update(cx, |session, cx| session.set_on_air(true, cx));
        wait_for(cx, "Evening Water · The Harbor Lights");
        // Simulate a different account snapshot even if no preceding busy state was observable.
        let slot = "test-account";
        let snapshot = |profile: uuid::Uuid, epoch| AccountsSnapshot {
            active_account_id: Some(slot.into()),
            accounts: vec![AccountSummary {
                id: slot.into(),
                webkit_profile_id: profile.to_string(),
                display_name: "Synthetic Account".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
            epoch,
        };
        let set_profile = |cx: &mut TestAppContext, profile, epoch| {
            state.update(cx, |state, cx| {
                state.accounts = Some(snapshot(profile, epoch));
                state.player = None;
                state.hear(Event::Ready {
                    engine: Engine::WKWebView,
                });
                cx.notify();
            });
            cx.run_until_parked();
        };
        set_profile(cx, uuid::Uuid::from_u128(10), 1);
        wait_for(cx, "");
        assert!(!cx.read(|cx| cx.global::<crate::on_air::View>().enabled));
        player.update(cx, |player, cx| {
            player.accept_for_account(Some(slot.into()), 7, Progress::at("playing", 7.), cx);
        });
        session.update(cx, |session, cx| session.set_on_air(true, cx));
        wait_for(cx, "Evening Water · The Harbor Lights");
        // A renewal performed by another copy may replace the WebView UUID under the same id.
        set_profile(cx, uuid::Uuid::from_u128(11), 2);
        wait_for(cx, "");
        assert!(!cx.read(|cx| cx.global::<crate::on_air::View>().enabled));
        state.update(cx, |state, cx| {
            state.host_gone();
            cx.notify();
        });
        session.update(cx, |session, cx| session.set_on_air(true, cx));
        wait_for(cx, "");
        assert!(!cx.read(|cx| cx.global::<crate::on_air::View>().enabled));
        session.update(cx, |session, cx| session.on_air.finish(cx));
        wait_for(cx, "");
        fs::remove_dir_all(&folder).unwrap();
    }

    /// The window with a song in its player, which `accept` then plays.
    fn listening(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
        let session = start(cx);
        let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(session, window, cx));
        // Nothing moves, or how often a part is built would hang on how fast the machine is.
        cx.update(|window, cx| {
            let mut theme = cx.global::<goosic_gpui_kit::Theme>().clone();
            theme.reduce_motion = true;
            cx.set_global(theme);
            window.refresh();
        });
        let player = shell.read_with(cx, |shell, _| shell.player_entity().clone());
        player.update(cx, |player, cx| player.show(Some(&song("one")), cx));
        sample(&shell, 1, Progress::at("playing", 1.), cx);
        (shell, cx)
    }

    fn sample(shell: &Entity<Shell>, at: u64, progress: Progress, cx: &mut VisualTestContext) {
        let player = shell.read_with(cx, |shell, _| shell.player_entity().clone());
        player.update(cx, |player, cx| player.accept(at, progress, cx));
        cx.run_until_parked();
    }

    /// How often the page, the sidebar and the bar are built while `act` runs.
    fn built(
        shell: &Entity<Shell>,
        cx: &mut VisualTestContext,
        act: impl FnOnce(&mut VisualTestContext),
    ) -> [usize; 3] {
        let before = shell.read_with(cx, |shell, cx| shell.builds(cx));
        act(cx);
        cx.run_until_parked();
        let after = shell.read_with(cx, |shell, cx| shell.builds(cx));
        std::array::from_fn(|part| after[part] - before[part])
    }

    /// Twenty samples, ten seconds of music, starting after `from`.
    fn play_on(shell: &Entity<Shell>, from: u64, cx: &mut VisualTestContext) {
        for at in from + 1..=from + 20 {
            sample(shell, at, Progress::at("playing", at as f64 * 0.5), cx);
        }
    }

    #[gpui::test]
    fn player_more_opens_the_room_as_a_separate_window(cx: &mut TestAppContext) {
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::AccountsSnapshot;
        let session = start(cx);
        let (state, player) = session.read_with(cx, |s, _| (s.state.clone(), s.player.clone()));
        state.update(cx, |s, cx| {
            s.accounts = Some(AccountsSnapshot::default());
            s.accounts_failed = false;
            s.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            cx.notify();
        });
        let mut track = song("listening-room-layout-fixture");
        track.title = "A Long Title for a Short Window".into();
        track.artist = "Synthetic Artist".into();
        player.update(cx, |p, cx| {
            p.problem = None;
            p.show(Some(&track), cx);
            p.accept(1, Progress::at("playing", 1.), cx);
        });
        let held = session.clone();
        let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(held, window, cx));
        shell.update_in(cx, |shell, window, cx| {
            shell.choose(
                Choice::Menu(
                    crate::menus::Kind::Player,
                    gpui::point(px(20.), px(20.)),
                    false,
                ),
                window,
                cx,
            );
        });
        cx.run_until_parked();
        // Keep the familiar Full-Screen Player at the end of the menu. The
        // new companion is its neighbor, reachable entirely from the keyboard.
        cx.simulate_keystrokes("up up");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let room = session.read_with(cx, |s, cx| {
            assert_eq!(cx.windows().len(), 2, "browsing window remains open");
            s.listening_room.expect("the menu opened the companion")
        });
        let mut display = VisualTestContext::from_window(room.into(), cx);
        // Read the rendered view's actual layout boxes, not a parallel geometry model.
        for (width, height, beside) in
            [(360., 360., false), (720., 560., false), (900., 360., true)]
        {
            display.simulate_resize(gpui::size(px(width), px(height)));
            display.run_until_parked();
            let art = display.debug_bounds("room-artwork").expect("visible cover");
            let words = display.debug_bounds("room-recording").expect("recording");
            let buttons = display.debug_bounds("room-transport").expect("transport");
            assert_eq!(art.size.width, art.size.height);
            assert!(art.left() >= px(0.) && art.top() >= px(0.));
            assert!(buttons.bottom() <= px(height) && buttons.right() <= px(width));
            assert!(buttons.size.height >= px(44.) && buttons.size.width >= px(132.));
            assert!(buttons.top() >= words.bottom());
            if beside {
                assert!(
                    art.size.width >= px(240.),
                    "use the space beside the recording"
                );
                assert!(words.left() >= art.right());
            } else {
                assert!(words.top() >= art.bottom(), "keep the centered stack");
            }
        }
        // No stale cover or transport should remain in the split layout during an ad.
        let mut ad = Progress::at("playing", 2.);
        ad.advertisement = true;
        player.update(cx, |p, cx| p.accept(2, ad, cx));
        display.run_until_parked();
        assert!(display.debug_bounds("room-artwork").is_none());
        assert!(display.debug_bounds("room-transport").is_none());
    }

    #[gpui::test]
    fn listening_room_reuses_session_and_only_opens_one_window(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::Explicit));
        let session = start(cx);
        let (state, player) = session.read_with(cx, |s, _| (s.state.clone(), s.player.clone()));
        session.update(cx, |s, cx| {
            s.open_listening_room(cx);
            s.open_listening_room(cx);
        });
        cx.run_until_parked();
        let room = session.read_with(cx, |s, cx| {
            assert_eq!(cx.windows().len(), 1);
            assert_eq!(s.state, state);
            assert_eq!(s.player, player);
            s.listening_room.expect("the room")
        });
        session.update(cx, |s, cx| s.open_listening_room(cx));
        cx.run_until_parked();
        session.read_with(cx, |s, cx| {
            assert_eq!(s.listening_room, Some(room));
            assert_eq!(cx.windows().len(), 1);
        });
        room.update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        session.read_with(cx, |s, cx| {
            assert!(s.listening_room.is_none());
            assert!(cx.windows().is_empty());
            assert_eq!(s.player, player);
            assert_eq!(s.state, state);
        });
    }

    #[gpui::test]
    fn only_the_bar_is_built_again_while_a_song_moves(cx: &mut TestAppContext) {
        let (shell, cx) = listening(cx);
        let (state, player) = shell.read_with(cx, |shell, _| {
            (shell.state_entity().clone(), shell.player_entity().clone())
        });
        // The tray, the menu bar, Discord, the media controls, the lyrics and the full and mini
        // players hear the player itself, every time.
        let told = Rc::new(Cell::new((0, 0)));
        let _heard = cx.update(|_, cx| {
            let (of_state, of_player) = (told.clone(), told.clone());
            [
                cx.observe(&state, move |_, _| {
                    let (states, players) = of_state.get();
                    of_state.set((states + 1, players));
                }),
                cx.observe(&player, move |_, _| {
                    let (states, players) = of_player.get();
                    of_player.set((states, players + 1));
                }),
            ]
        });
        assert_eq!(built(&shell, cx, |cx| play_on(&shell, 1, cx)), [0, 0, 20]);
        assert_eq!(told.get(), (0, 20));

        let turned = built(&shell, cx, |cx| {
            for step in 1..=20 {
                let to = f64::from(step) / 20.;
                player.update(cx, |player, cx| player.set_volume_position(to, cx));
            }
        });
        assert_eq!(turned, [0, 0, 20]);
    }

    #[gpui::test]
    fn the_page_hears_what_it_shows_of_the_player(cx: &mut TestAppContext) {
        let (shell, cx) = listening(cx);
        let player = shell.read_with(cx, |shell, _| shell.player_entity().clone());
        let paused = built(&shell, cx, |cx| {
            sample(&shell, 2, Progress::at("paused", 2.), cx);
        });
        assert_eq!(paused, [1, 1, 1]);
        let played = built(&shell, cx, |cx| {
            sample(&shell, 3, Progress::at("playing", 2.), cx);
        });
        assert_eq!(played, [1, 1, 1]);
        // At once, not with the next sample.
        let pressed = built(&shell, cx, |cx| {
            player.update(cx, |player, cx| player.toggle(cx));
        });
        assert_eq!(pressed, [1, 1, 1]);
        let another = built(&shell, cx, |cx| {
            player.update(cx, |player, cx| {
                player.song = Some(song("two"));
                cx.notify();
            });
        });
        assert_eq!(another, [1, 1, 1]);

        // What an advertisement holds back is the state's, and it says so as one starts and ends.
        let mut advertisement = Progress::at("playing", 3.);
        advertisement.advertisement = true;
        for (at, progress) in [(4, advertisement), (5, Progress::at("playing", 3.))] {
            let changed = built(&shell, cx, |cx| sample(&shell, at, progress, cx));
            assert_eq!(changed, [1, 1, 1]);
        }
    }

    #[gpui::test]
    fn settings_follow_the_samples_in_debug_mode(cx: &mut TestAppContext) {
        let (shell, cx) = listening(cx);
        let state = shell.read_with(cx, |shell, _| shell.state_entity().clone());
        state.update(cx, |state, cx| {
            let _ = state.load_route("settings".into(), true, None);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(built(&shell, cx, |cx| play_on(&shell, 1, cx)), [0, 0, 20]);
        cx.update(|_, cx| Preferences::change(cx, |kept| kept.debug_mode = true));
        assert_eq!(
            built(&shell, cx, |cx| play_on(&shell, 21, cx)),
            [20, 20, 20]
        );
    }

    #[gpui::test]
    fn the_page_waits_under_the_full_player_and_is_up_to_date_after_it(cx: &mut TestAppContext) {
        let (shell, cx) = listening(cx);
        let full = |cx: &mut VisualTestContext| {
            shell.update_in(cx, |shell, window, cx| {
                shell.choose(Choice::FullPlayer, window, cx)
            });
            cx.run_until_parked();
        };
        full(cx);
        assert_eq!(built(&shell, cx, |cx| play_on(&shell, 1, cx))[..2], [0, 0]);
        assert_ne!(built(&shell, cx, full)[..2], [0, 0]);
        // It is built once more to be kept, and replayed from then on.
        play_on(&shell, 21, cx);
        assert_eq!(built(&shell, cx, |cx| play_on(&shell, 41, cx)), [0, 0, 20]);
    }

    #[gpui::test]
    fn what_floats_over_the_bar_is_pressed_before_it(cx: &mut TestAppContext) {
        let (shell, cx) = listening(cx);
        cx.simulate_resize(gpui::size(gpui::px(700.), gpui::px(700.)));
        play_on(&shell, 1, cx);
        let state = shell.read_with(cx, |shell, _| shell.state_entity().clone());
        let shuffled = |cx: &mut VisualTestContext| state.read_with(cx, |s, _| s.queue().shuffle);
        let press = |x: usize, cx: &mut VisualTestContext| {
            let at = gpui::point(gpui::px(x as f32), gpui::px(656.));
            cx.simulate_click(at, gpui::Modifiers::default());
            cx.run_until_parked();
        };
        // The bar's first button, which the sidebar covers once it is open.
        let shuffle = (0..200).step_by(8).find(|x| {
            press(*x, cx);
            shuffled(cx)
        });
        let shuffle = shuffle.expect("the bar can be pressed after it was replayed");

        shell.update_in(cx, |shell, window, cx| {
            let sidebar = Choice::Shortcut(crate::shortcuts::Shortcut::Sidebar);
            shell.choose(sidebar, window, cx)
        });
        play_on(&shell, 21, cx);
        press(shuffle, cx);
        assert!(shuffled(cx), "the press went through the sidebar");
        // Beside the sidebar a press puts it away, and the bar can be pressed again.
        press(690, cx);
        play_on(&shell, 41, cx);
        press(shuffle, cx);
        assert!(!shuffled(cx));
    }

    #[gpui::test]
    fn tab_goes_the_same_way_through_parts_that_were_replayed(cx: &mut TestAppContext) {
        let (shell, cx) = listening(cx);
        let round = |cx: &mut VisualTestContext| -> Vec<_> {
            (0..40)
                .map(|_| {
                    cx.update(|window, cx| {
                        window.focus_next(cx);
                        window.focused(cx)
                    })
                })
                .collect()
        };
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        play_on(&shell, 1, cx);
        let replayed = round(cx);
        cx.update(|window, cx| {
            window.blur(cx);
            window.refresh();
        });
        cx.run_until_parked();
        let first = &replayed[0];
        assert!(first.is_some() && replayed.iter().any(|at| at != first));
        assert_eq!(round(cx), replayed);
    }

    #[gpui::test]
    fn session_keeps_state_when_main_window_closes_and_reopens(cx: &mut gpui::TestAppContext) {
        let session = start(cx);
        let (state, player) = session.read_with(cx, |s, _| (s.state.clone(), s.player.clone()));

        let first = cx.add_window(|window, cx| Shell::new(session.clone(), window, cx));
        session.update(cx, |s, _| s.main = Some(first));
        let bounds = first
            .update(cx, |_, window, _| window.window_bounds())
            .unwrap();
        session.update(cx, |s, _| s.remember_bounds(bounds));

        first
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();

        session.read_with(cx, |s, _| {
            assert!(s.main.is_none());
            assert_eq!(s.state, state);
            assert_eq!(s.player, player);
        });

        let second = cx.add_window(|window, cx| Shell::new(session.clone(), window, cx));
        session.update(cx, |s, _| s.main = Some(second));
        second
            .read_with(cx, |shell, _| {
                assert_eq!(shell.state_entity(), &state);
                assert_eq!(shell.player_entity(), &player);
            })
            .unwrap();
    }

    /// The mini player outlives the main window, and its song menu still leads somewhere.
    #[gpui::test]
    fn what_is_asked_without_the_main_window_is_done_in_the_new_one(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::Explicit));
        let session = start(cx);
        let state = session.read_with(cx, |s, _| s.state.clone());
        let artist = EntityReference::Artist("UCfixture".into());
        let place = Place::Entity {
            entity: artist.clone(),
            title: "Example Artist".into(),
        };
        // Without a service the artist's page is refused, but it is the page that was asked for.
        // Settings needs none.
        for (choice, page) in [
            (Choice::Open(artist, "Example Artist".into()), place.key()),
            (Choice::Shortcut(Shortcut::Settings), "settings".into()),
        ] {
            let at = |cx: &mut TestAppContext| {
                state.read_with(cx, |s, _| s.failed().unwrap_or(&s.route).to_owned())
            };
            assert_ne!(at(cx), page);
            session.update(cx, |s, cx| s.choose_from_mini(choice, cx));
            cx.run_until_parked();
            assert_eq!(at(cx), page);
            assert_eq!(cx.windows().len(), 1);
            let main = session.read_with(cx, |s, _| {
                assert!(s.asked_of_main.is_none(), "it is asked once");
                s.main.expect("the new window")
            });
            main.update(cx, |_, window, _| window.remove_window())
                .unwrap();
            cx.run_until_parked();
        }
    }

    /// Both ways to it held the session while the main window asked the session for the mini
    /// player, which closed the app (issue #624).
    #[gpui::test]
    fn the_mini_player_shortcut_opens_one_mini_player_from_anywhere(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::Explicit));
        let session = start(cx);
        session.update(cx, |s, cx| s.open_or_focus_main(cx));
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);

        // The Mac's menu bar, and its key.
        let weak = session.downgrade();
        cx.update(|cx| press_in_main(&weak, Shortcut::MiniPlayer, cx));
        cx.run_until_parked();
        assert!(session.read_with(cx, |s, _| s.mini.is_some()));
        assert_eq!(cx.windows().len(), 2);

        // The same key heard by the mini player itself.
        let again = Choice::Shortcut(Shortcut::MiniPlayer);
        session.update(cx, |s, cx| s.choose_from_mini(again, cx));
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 2);
    }

    // A synthetic acknowledged sample is not proof that WebKit produces audio while hidden.
    // This checks the distinct boundary at which a tray or relaunch restores the listening UI.
    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn a_hidden_linux_session_keeps_acknowledged_progress_when_the_tray_reopens_it(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_quit_mode(gpui::QuitMode::Explicit));
        let session = start(cx);
        session.update(cx, |s, cx| s.open_or_focus_main(cx));
        cx.run_until_parked();
        let first = session.read_with(cx, |s, _| s.main.expect("the first window"));
        let player = session.read_with(cx, |s, _| s.player.clone());
        player.update(cx, |p, cx| {
            p.show(Some(&song("offline-fixture")), cx);
            p.accept(1, Progress::at("playing", 10.), cx);
        });
        first.update(cx, |_, w, _| w.remove_window()).unwrap();
        cx.run_until_parked();
        session.read_with(cx, |s, cx| {
            assert!(cx.windows().is_empty());
            assert!(s.main.is_none() && !s.quitting);
        });

        player.update(cx, |p, cx| p.accept(2, Progress::at("playing", 70.), cx));
        session.update(cx, |s, cx| {
            s.handle_tray(crate::tray::TrayEvent::Open, cx);
            s.open_or_focus_main(cx); // a simultaneous second launch must not create a second window
        });
        cx.run_until_parked();
        let restored = session.read_with(cx, |s, cx| {
            assert_eq!(cx.windows().len(), 1);
            s.main.expect("the restored window")
        });
        assert_ne!(restored.window_id(), first.window_id());
        restored
            .read_with(cx, |shell, cx| {
                assert_eq!(shell.player_entity(), &player);
                let snapshot = shell.player_entity().read(cx).snapshot(cx);
                assert_eq!(snapshot.track.unwrap().id, "offline-fixture");
                assert!(!snapshot.is_paused);
                assert_eq!(snapshot.current_time, 70.);
            })
            .unwrap();
    }

    #[test]
    fn the_mini_player_is_one_of_goosics_windows() {
        let bounds = Bounds::new(
            gpui::point(px(100.), px(50.)),
            gpui::size(Size::MINI_PLAYER_WIDTH, Size::MINI_PLAYER_HEIGHT),
        );
        let options = mini_window(bounds);
        assert_eq!(options.app_id.as_deref(), Some(APP_ID));
        assert_eq!(
            options.window_background,
            WindowBackgroundAppearance::Blurred
        );
        assert!(matches!(options.window_bounds, Some(WindowBounds::Windowed(at)) if at == bounds));
    }
}

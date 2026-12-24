//! The window's root: the page as wide as the window, with the sidebar and the player floating
//! over it. It holds what only the window knows (its width, whether the sidebar is open, how far the
//! page has scrolled), reads everything else from `ShellState`, and carries out its orders.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use goosic_gpui::state::{Order, Place, ShellState};
use goosic_gpui_kit::motion::{arrive, blend, follow};
use goosic_gpui_kit::{
    decor, focus_navigation, focus_region, glass_surface, themed, tokens, Artwork, Button,
    ButtonStyle, Glass, Heading, Icon, IconButton, Motion, Popover, Radius, ScrollView, Segmented,
    Sight, Size, Space, TextField, TextFieldEvent, TextRole, Theme, Toast,
};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::discord::Playing;
use goosic_shell_support::hero;
use goosic_shell_support::navigation::{EntityReference, Route, SearchFilter};
use goosic_shell_support::{ServiceClient, ServiceClientBuilder};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Bounds, Context, Entity,
    FocusHandle, PathPromptOptions, Pixels, ScrollHandle, SharedString, StyleRefinement,
    Subscription, Task, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};

use crate::appearance;
use crate::backdrop::{self, Backdrop};
use crate::covers::Covers;
use crate::dialog::{Ask, Dialog};
use crate::discord::Presence;
use crate::frame;
use crate::full_player::FullPlayer;
use crate::hero::{page_theme, visibility, Hero};
use crate::lyrics_view::LyricsView;
use crate::menus::{Kind, Menus};
use crate::mini_player::MiniPlayer;
use crate::page::{self, Choice, Insets, Showing};
use crate::player::Player;
use crate::player_bar::PlayerBar;
use crate::preferences::Preferences;
use crate::queue_panel::QueuePanel;
use crate::saved_queue;
use crate::search::{self, Search};
use crate::settings;
use crate::shortcuts::{shortcut, Shortcut};
use crate::sidebar::{self, Destination, Form, Sidebar, Who};

/// How long a notice stays.
const NOTICE: Duration = Duration::from_secs(4);
/// How far from the end of the page the next part is asked for.
const LOAD_AHEAD: Pixels = px(600.);
/// How long after a change the queue is written down.
const QUEUE_SETTLES: Duration = Duration::from_secs(3);
/// How far one press of a key moves the song.
const SKIP: f64 = 10.;
/// The largest lyrics file that is read.
const LYRICS_FILE_MAX: u64 = 2 * 1024 * 1024;

/// What the panel beside the page shows, and the full and mini players' own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Lyrics,
    UpNext,
}

pub struct Shell {
    state: Entity<ShellState>,
    player: Entity<Player>,
    /// The page the scroll position belongs to.
    shown: String,
    hero: Option<Hero>,
    about_open: bool,
    docked: bool,
    expanded: bool,
    volume_open: Entity<bool>,
    panel: Option<Panel>,
    queue: Entity<QueuePanel>,
    lyrics: Entity<LyricsView>,
    search: Entity<Search>,
    menus: Entity<Menus>,
    dialog: Option<Entity<Dialog>>,
    full: Entity<FullPlayer>,
    full_open: bool,
    /// What the side panel last showed, drawn while it closes.
    last_panel: Panel,
    mini: Option<WindowHandle<MiniPlayer>>,
    mini_opening: bool,
    backdrop: Backdrop,
    /// Finds a song in the playlist on screen.
    find: Entity<TextField>,
    /// What the theme was last made from: the system's own appearance and the settings.
    system_dark: bool,
    themed_by: (String, bool),
    queue_saved: (u64, Option<u64>),
    saving: Option<Task<()>>,
    discord: Presence,
    /// What the menu bar was last built from.
    #[cfg(target_os = "macos")]
    menu_bar: Option<crate::menu_bar::Shown>,
    scroll: ScrollHandle,
    sight: Sight,
    placement: Placement,
    page_layer: Entity<Layer>,
    controls_layer: Entity<Layer>,
    /// The full player hid both of them in the last frame.
    covered: bool,
    notice: Option<SharedString>,
    notices: u64,
    /// The notice is up. Its words stay while it leaves.
    noticing: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// Where everything in the window stands, for one frame.
#[derive(Clone, Copy)]
struct Placement {
    form: Form,
    /// How far the sidebar is into being docked, or floating.
    docked: f32,
    floated: f32,
    width: Pixels,
    /// What the sidebar and the side panel take of it.
    reserved: Pixels,
    panel: Pixels,
}

impl Placement {
    /// What the sidebar and the panel leave of the page.
    fn visible(&self) -> Pixels {
        self.width - self.reserved - self.panel
    }

    /// What the player may take of that.
    fn available(&self) -> Pixels {
        self.visible() - Size::PLAYER_SIDE_CLEARANCE * 2.
    }
}

/// A part of the window drawn again only when the shell itself changes. Lyrics sung word by word
/// and the full player's colours move many times a second, and what stands beside or beneath them
/// is replayed as it was instead of being built and laid out for each of their frames.
struct Layer {
    shell: WeakEntity<Shell>,
    draw: fn(&mut Shell, &mut Window, &mut Context<Shell>) -> AnyElement,
    _shell: Subscription,
}

impl Layer {
    fn new(
        draw: fn(&mut Shell, &mut Window, &mut Context<Shell>) -> AnyElement,
        cx: &mut Context<Shell>,
    ) -> Entity<Self> {
        let shell = cx.entity();
        cx.new(|cx| Self {
            shell: shell.downgrade(),
            draw,
            _shell: cx.observe(&shell, |_, _, cx| cx.notify()),
        })
    }
}

impl Render for Layer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draw = self.draw;
        let drawn = self.shell.update(cx, |shell, cx| draw(shell, window, cx));
        div().relative().size_full().children(drawn.ok())
    }
}

/// What a resize does to the sidebar. The listener's choice holds until the window crosses the
/// docking width, which restores that side's default.
/// TODO(contract C2): the shared window layout rule, with the side panel, replaces this.
fn after_resize(width: Pixels, was_docked: bool, expanded: bool) -> (bool, bool) {
    let docked = width >= Size::SIDEBAR_DOCKS_FROM;
    (
        docked,
        if docked == was_docked {
            expanded
        } else {
            docked
        },
    )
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

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        let volume_open = cx.new(|_| false);
        let search = cx.new(|cx| Search::new(state.clone(), cx));
        let choose: page::OnChoose = {
            let shell = cx.entity().downgrade();
            Rc::new(move |choice, window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.choose(choice, window, cx));
            })
        };
        let queue = cx.new(|_| QueuePanel::new(state.clone(), choose.clone()));
        let lyrics = cx.new(|cx| LyricsView::new(state.clone(), player.clone(), false, cx));
        let menus = cx.new(|cx| Menus::new(state.clone(), player.clone(), choose.clone(), cx));
        let full = cx.new(|cx| FullPlayer::new(state.clone(), player.clone(), choose, cx));
        let find = cx.new(|cx| TextField::new(cx, "Find in playlist", "Find in playlist"));

        let system_dark = appearance::system_dark(window);
        let theme = appearance::theme(system_dark, None, cx);
        cx.set_global(theme);
        let subscriptions = vec![
            cx.observe(&state, |shell, _, cx| shell.state_changed(cx)),
            cx.observe(&player, |shell, _, cx| {
                shell.tell_discord(cx);
                #[cfg(target_os = "macos")]
                shell.refresh_menu_bar(cx);
                cx.notify();
            }),
            // The Discord switch counts for the song that is already playing.
            cx.observe_global::<crate::preferences::Kept>(|shell, cx| shell.tell_discord(cx)),
            cx.observe_global::<crate::updater::Updates>(|shell, cx| {
                if let Some(news) = crate::updater::Updates::take_news(cx) {
                    shell.say(news, cx);
                }
                cx.notify();
            }),
            cx.observe(&volume_open, |_, _, cx| cx.notify()),
            cx.subscribe_in(&find, window, |shell, field, event, window, cx| {
                let typed = match event {
                    TextFieldEvent::Changed(text) => text.to_string(),
                    // Escape empties the field, and once empty leaves it.
                    TextFieldEvent::Cancelled => {
                        if field.read(cx).text().is_empty() {
                            shell.take_focus(window, cx);
                        }
                        field.update(cx, |field, cx| field.set_text("", cx));
                        String::new()
                    }
                    TextFieldEvent::Submitted(_) => return,
                };
                shell.state.update(cx, |state, cx| {
                    if state.track_filter != typed {
                        state.track_filter = typed;
                        cx.notify();
                    }
                });
            }),
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.observe_global::<crate::accessibility::System>(|shell, cx| shell.retheme(cx)),
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    crate::accessibility::again(cx);
                }
            }),
            cx.observe_window_appearance(window, |shell, window, cx| {
                shell.system_dark = appearance::system_dark(window);
                shell.retheme(cx);
            }),
            cx.on_app_quit(|shell, cx| {
                shell.save_queue(cx);
                async {}
            }),
        ];
        let docked = window.viewport_size().width >= Size::SIDEBAR_DOCKS_FROM;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut shell = Self {
            state,
            player,
            shown: String::new(),
            hero: None,
            about_open: false,
            docked,
            expanded: docked,
            volume_open,
            panel: None,
            queue,
            lyrics,
            search,
            menus,
            dialog: None,
            full,
            full_open: false,
            last_panel: Panel::Lyrics,
            mini: None,
            mini_opening: false,
            backdrop: Backdrop::default(),
            find,
            system_dark,
            themed_by: ("system".into(), false),
            queue_saved: (0, None),
            saving: None,
            discord: Presence::default(),
            #[cfg(target_os = "macos")]
            menu_bar: None,
            scroll: ScrollHandle::new(),
            sight: Sight::default(),
            placement: Placement {
                form: Form::Rail,
                docked: 0.,
                floated: 0.,
                width: px(0.),
                reserved: px(0.),
                panel: px(0.),
            },
            page_layer: Layer::new(Self::page, cx),
            controls_layer: Layer::new(Self::controls, cx),
            covered: false,
            notice: None,
            notices: 0,
            noticing: false,
            focus,
            _subscriptions: subscriptions,
        };
        let first = std::env::var("GOOSIC_START_ROUTE")
            .ok()
            .and_then(|raw| start_place(&raw));
        shell.state.update(cx, |state, cx| {
            state.start(first, saved_queue::load());
            cx.notify();
        });
        // The other windows belong to this one, and the music stops with it.
        #[cfg(target_os = "macos")]
        shell.join_the_mac(window, cx);
        let main = window.window_handle().window_id();
        cx.on_window_closed(move |cx, closed| {
            if closed == main {
                cx.quit();
            }
        })
        .detach();
        // Development only: open what a press would, so a capture needs no pointer or focus.
        match std::env::var("GOOSIC_SHOW").as_deref() {
            Ok("account") => {
                let at = gpui::point(px(30.), window.viewport_size().height - px(70.));
                cx.defer_in(window, move |shell, window, cx| {
                    shell.choose(Choice::Menu(Kind::Account, at, true), window, cx)
                });
            }
            Ok("sidebar") => shell.expanded = !docked,
            Ok("queue") => shell.panel = Some(Panel::UpNext),
            Ok("lyrics") => shell.panel = Some(Panel::Lyrics),
            Ok("volume") => shell.volume_open.update(cx, |open, _| *open = true),
            Ok(
                what @ ("scrolled" | "play" | "ending" | "about" | "full" | "mini" | "more"
                | "new-playlist" | "sign-in"),
            ) => {
                let what = what.to_owned();
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(NOTICE).await;
                    let _ = this.update_in(cx, |shell, window, cx| match what.as_str() {
                        "play" => shell.choose(Choice::PlayPage, window, cx),
                        "ending" => shell.play_to_the_end(window, cx),
                        "about" => shell.choose(Choice::About, window, cx),
                        "full" => shell.choose(Choice::FullPlayer, window, cx),
                        "mini" => shell.choose(Choice::MiniPlayer, window, cx),
                        "more" => {
                            let size = window.viewport_size();
                            let at = gpui::point(size.width - px(300.), size.height - px(80.));
                            shell.choose(Choice::Menu(Kind::Player, at, true), window, cx)
                        }
                        "sign-in" => shell.ask(cx, |state| {
                            let _ = state.sign_in();
                        }),
                        "new-playlist" => {
                            shell.choose(Choice::Ask(Ask::NewPlaylist(None)), window, cx)
                        }
                        _ => {
                            shell.scroll.set_offset(gpui::point(px(0.), px(-140.)));
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            _ => {}
        }
        // Development only: a station from one song, to exercise the player end to end.
        if let Ok(video_id) = std::env::var("GOOSIC_DEMO_SONG") {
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
            shell.choose(Choice::Station(Box::new(song)), window, cx);
        }
        shell
    }

    /// Development only: plays the page, then moves near the end of the first song, so what
    /// follows a song that ends can be watched without waiting for one.
    fn play_to_the_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose(Choice::PlayPage, window, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE * 4).await;
            let _ = this.update(cx, |shell, cx| {
                shell.player.update(cx, |player, cx| {
                    player.seek(player.duration() - 8., cx);
                });
            });
        })
        .detach();
    }

    fn open(&mut self, place: Place, remember: bool, cx: &mut Context<Self>) {
        let key = place.key();
        self.state.update(cx, |state, cx| {
            // A refusal is the page's to show, with Try again.
            let _ = state.load_route(key, remember, None);
            cx.notify();
        });
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if !state.stay_here() {
                let _ = state.go_back();
            }
            cx.notify();
        });
    }

    fn state_changed(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.route != self.shown {
            self.shown = state.route.clone();
            self.about_open = false;
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
            self.find.update(cx, |field, cx| field.set_text("", cx));
        }
        let state = self.state.read(cx);
        let volume = state.settings.as_ref().map(|s| (s.volume, s.muted));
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
                Order::Host(command) => self.player.update(cx, |player, _| player.tell(command)),
                Order::Say(text) => self.say(text, cx),
            }
        }
        // A queue put back at launch shows its song before anything plays.
        let current = self.state.read(cx).current_track().cloned();
        self.player
            .update(cx, |player, cx| player.show(current.as_ref(), cx));
        let chosen = self.state.read(cx).settings.as_ref();
        let chosen = chosen.map(|settings| (settings.theme.clone(), settings.reduce_motion));
        if chosen.is_some_and(|chosen| chosen != self.themed_by) {
            self.retheme(cx);
        }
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
        }
        let version = self.state.read(cx).queue_version();
        if version != self.queue_saved {
            self.queue_saved = version;
            self.saving = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(QUEUE_SETTLES).await;
                let _ = this.update(cx, |shell, cx| shell.save_queue(cx));
            }));
        }
        cx.notify();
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

    /// Draws the windows as the system and the listener ask.
    fn retheme(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.read(cx).settings.clone();
        if let Some(settings) = &settings {
            self.themed_by = (settings.theme.clone(), settings.reduce_motion);
        }
        let theme = appearance::theme(self.system_dark, settings.as_ref(), cx);
        cx.set_global(theme);
        cx.refresh_windows();
    }

    /// What only the Mac asks of a window and an app.
    #[cfg(target_os = "macos")]
    fn join_the_mac(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::mac;
        // Closing the window leaves the music playing, and the Dock brings it back.
        window.on_window_should_close(cx, |window, _| {
            mac::put_away(window);
            false
        });
        let (main, shell) = (window.window_handle(), cx.entity().downgrade());
        // The app's, not the window's: the mini player and the menu bar press these too.
        let app: &mut gpui::App = cx;
        app.on_action(move |press: &crate::menu_bar::Press, cx: &mut gpui::App| {
            let pressed = press.0;
            let shell = shell.clone();
            // The window that heard the key is busy with it until this returns.
            cx.defer(move |cx| {
                let _ = main.update(cx, |_, window, cx| {
                    if pressed.shows_the_window() {
                        mac::bring_back(window, cx);
                    }
                    let _ = shell.update(cx, |shell, cx| shell.press(pressed, window, cx));
                });
            });
        });
        let mut slept = mac::watch_sleep();
        let player = self.player.downgrade();
        cx.spawn(async move |_, cx| {
            use futures::StreamExt;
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
        let queue = state.queue();
        let song = player.song.as_ref();
        let shown = crate::menu_bar::Shown {
            playing: player.is_playing() || player.is_loading(),
            can_toggle: player.can_toggle(),
            can_skip: !queue.entries.is_empty() && state.can_change_track(),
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

    fn save_queue(&self, cx: &gpui::App) {
        if let Some(queue) = self.state.read(cx).queue_to_save() {
            saved_queue::save(queue.as_deref());
        }
    }

    /// The page the window is about: the one asked for, or the one showing.
    fn at(&self, cx: &gpui::App) -> String {
        let state = self.state.read(cx);
        let asked = state.loading().or(state.failed());
        asked.unwrap_or(&state.route).to_owned()
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let _ = state.load_more();
            cx.notify();
        });
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let _ = state.open_search_page();
            cx.notify();
        });
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn go(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        if !self.docked {
            self.expanded = false;
        }
        match to {
            Destination::Page(Route::Search) => self.open_search(window, cx),
            Destination::Library(section) => self.ask(cx, |state| {
                let _ = state.show_library_section(section);
            }),
            to => {
                let key = to.place().key();
                let state = self.state.read(cx);
                let here = state.loading().unwrap_or(&state.route) == key;
                if !here || state.failed().is_some() {
                    self.open(to.place(), true, cx);
                }
            }
        }
        cx.notify();
    }

    fn ask(&self, cx: &mut Context<Self>, ask: impl FnOnce(&mut ShellState)) {
        self.state.update(cx, |state, cx| {
            ask(state);
            cx.notify();
        });
    }

    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::Open(entity, title) => {
                self.leave_full(window, cx);
                self.open(Place::Entity { entity, title }, true, cx)
            }
            Choice::About => {
                self.about_open = true;
                cx.notify();
            }
            Choice::Toggle => self.player.update(cx, |player, cx| player.toggle(cx)),
            // What these ask of the player comes back as orders.
            Choice::Station(song) => self.ask(cx, |state| state.play_from_shelf(*song)),
            Choice::Row(index) => self.ask(cx, |state| state.play_from_page(index)),
            Choice::PlayPage => self.ask(cx, |state| state.play_page(false)),
            Choice::ShufflePage => self.ask(cx, |state| state.play_page(true)),
            Choice::Menu(kind, at, above) => self.menus.update(cx, |menus, cx| {
                menus.open(kind, at, above, window, cx);
            }),
            Choice::Ask(ask) => self.open_dialog(ask, window, cx),
            Choice::Section(section) => self.ask(cx, |state| {
                let _ = state.show_library_section(section);
            }),
            Choice::Save(saved) => self.keep_page(saved, cx),
            Choice::Subscribe(on) => self.keep_page(on, cx),
            Choice::Lyrics => self.toggle_panel(Panel::Lyrics, cx),
            Choice::UpNext => self.toggle_panel(Panel::UpNext, cx),
            Choice::FullPlayer if self.full_open => self.leave_full(window, cx),
            Choice::FullPlayer => self.enter_full(window, cx),
            Choice::MiniPlayer => self.open_mini(window, cx),
            Choice::ShowMain => {}
            Choice::Settings => {
                self.leave_full(window, cx);
                self.go(Destination::Page(Route::Settings), window, cx)
            }
            Choice::ImportLyrics => self.import_lyrics(cx),
            Choice::Shortcut(pressed) => self.press(pressed, window, cx),
        }
    }

    /// Saves the playlist on screen, or subscribes to its artist, or undoes either.
    fn keep_page(&self, keep: bool, cx: &mut Context<Self>) {
        self.ask(cx, |state| {
            let name = state.page.as_ref().map(|page| page.title.clone());
            let name = name.unwrap_or_default();
            // A refusal is said by the state itself.
            let _ = match Place::parse(&state.route) {
                Some(Place::Entity {
                    entity: EntityReference::Playlist(id),
                    ..
                }) => state.save_playlist(&id, &name, keep),
                Some(Place::Entity {
                    entity: EntityReference::Artist(id),
                    ..
                }) => state.follow_artist(&id, &name, keep),
                _ => Ok(()),
            };
        });
    }

    fn toggle_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.full_open {
            return self.full.update(cx, |full, cx| full.toggle(panel, cx));
        }
        self.panel = (self.panel != Some(panel)).then_some(panel);
        match self.panel {
            Some(Panel::Lyrics) => self.lyrics.update(cx, |lyrics, cx| lyrics.follow(cx)),
            Some(Panel::UpNext) => self.queue.read(cx).show_current(cx),
            None => {}
        }
        cx.notify();
    }

    fn open_dialog(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(ask, Ask::NewPlaylist(_)) && !self.state.read(cx).signed_in() {
            return self.say("Sign in to make playlists.".into(), cx);
        }
        let shell = cx.entity().downgrade();
        let close = Rc::new(move |window: &mut Window, cx: &mut gpui::App| {
            let _ = shell.update(cx, |shell, cx| {
                shell.dialog = None;
                shell.take_focus(window, cx);
                cx.notify();
            });
        });
        let state = self.state.clone();
        self.dialog = Some(cx.new(|cx| Dialog::new(ask, state, close, window, cx)));
        cx.notify();
    }

    /// Gives the keyboard to the window itself, whichever of its faces is showing.
    fn take_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.full_open {
            self.full.update(cx, |full, cx| full.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    fn enter_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player.read(cx).song.is_none() {
            return self.say("Choose a song to start listening.".into(), cx);
        }
        self.full_open = true;
        self.volume_open.update(cx, |open, _| *open = false);
        self.take_focus(window, cx);
        cx.notify();
    }

    fn leave_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.full_open, false) {
            self.take_focus(window, cx);
            cx.notify();
        }
    }

    fn open_mini(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_full(window, cx);
        if let Some(mini) = &self.mini {
            let shown = mini.update(cx, |_, window, _| window.activate_window());
            if shown.is_ok() {
                return;
            }
        }
        let (main, shell) = (window.window_handle(), cx.entity().downgrade());
        let choose: page::OnChoose = Rc::new(move |choice, _, cx| {
            let shell = shell.clone();
            let _ = main.update(cx, |_, window, cx| {
                // What only the main window can show brings it to the front.
                if !matches!(choice, Choice::Shortcut(_)) {
                    window.activate_window();
                }
                let _ = shell.update(cx, |shell, cx| shell.choose(choice, window, cx));
            });
        });
        let size = gpui::size(Size::MINI_PLAYER_WIDTH, Size::MINI_PLAYER_HEIGHT);
        let area = window.bounds();
        let at = gpui::point(
            area.right() - size.width - Space::XL,
            area.top() + Space::XL * 2.,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(at, size))),
            titlebar: Some(TitlebarOptions {
                title: Some("Goosic Mini Player".into()),
                appears_transparent: true,
                // Out of sight: it has a Close of its own among its controls.
                traffic_light_position: Some(gpui::point(px(-100.), px(-100.))),
            }),
            window_decorations: Some(gpui::WindowDecorations::Client),
            window_min_size: Some(gpui::size(px(280.), Size::MINI_PLAYER_HEIGHT)),
            kind: WindowKind::Floating,
            ..Default::default()
        };
        let (state, player) = (self.state.clone(), self.player.clone());
        if std::mem::replace(&mut self.mini_opening, true) {
            return;
        }
        let opening = cx.open_window(options, |window, cx| {
            cx.new(|cx| MiniPlayer::new(state, player, choose, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |shell, cx| {
                shell.mini_opening = false;
                match opened {
                    Ok(mini) => shell.mini = Some(mini),
                    Err(error) => {
                        log::warn!("the mini player did not open: {error}");
                        shell.say("The mini player didn't open.".into(), cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Lyrics with times from a file, for the song that is playing now.
    fn import_lyrics(&mut self, cx: &mut Context<Self>) {
        let Some(song) = self.state.read(cx).current_track().cloned() else {
            return;
        };
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move {
                    let size = std::fs::metadata(&path).ok()?.len();
                    let bytes = (size <= LYRICS_FILE_MAX).then(|| std::fs::read(&path).ok())??;
                    serde_json::from_slice(&bytes).ok()
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                let Some(document) = read else {
                    let problem = "Goosic couldn't read that file. Choose a timed lyrics JSON \
                                   file smaller than 2 MB.";
                    return shell.say(problem.into(), cx);
                };
                let used = shell.state.update(cx, |state, cx| {
                    cx.notify();
                    state.import_lyrics(&song.video_id, document)
                });
                if !used {
                    let problem = "The song changed. Import lyrics for the current song.";
                    shell.say(problem.into(), cx);
                }
            });
        })
        .detach();
    }

    fn press(&mut self, pressed: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.player.read(cx).position();
        match pressed {
            Shortcut::Toggle => {
                if self.player.read(cx).can_toggle() {
                    self.player.update(cx, |player, cx| player.toggle(cx));
                }
            }
            Shortcut::Next => self.ask(cx, |state| state.move_track(true, false, at)),
            Shortcut::Previous => self.ask(cx, |state| state.move_track(false, false, at)),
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
            Shortcut::Shuffle => self.ask(cx, ShellState::toggle_shuffle),
            Shortcut::Repeat => self.ask(cx, ShellState::cycle_repeat),
            Shortcut::Like => {
                if let Some(song) = self.player.read(cx).song.clone() {
                    self.ask(cx, |state| {
                        let _ = state
                            .toggle_rating(&song, goosic_gpui::web_host::protocol::Rating::Like);
                    });
                }
            }
            Shortcut::Search => {
                self.leave_full(window, cx);
                self.open_search(window, cx)
            }
            Shortcut::Find => {
                if self.finds(cx) && !self.full_open {
                    let field = self.find.read(cx).focus_handle();
                    window.focus(&field, cx);
                }
            }
            Shortcut::Lyrics => self.toggle_panel(Panel::Lyrics, cx),
            Shortcut::UpNext => self.toggle_panel(Panel::UpNext, cx),
            Shortcut::MiniPlayer => self.open_mini(window, cx),
            Shortcut::FullPlayer => self.choose(Choice::FullPlayer, window, cx),
            Shortcut::FullScreen => window.toggle_fullscreen(),
            Shortcut::Sidebar => {
                self.expanded = !self.expanded;
                cx.notify();
            }
            Shortcut::Settings => self.choose(Choice::Settings, window, cx),
            Shortcut::Back => {
                if self.full_open {
                    self.leave_full(window, cx);
                } else if !self.state.read(cx).history.is_empty() {
                    self.back(cx);
                }
            }
        }
    }

    /// The page on screen is a playlist, whose songs can be found and sorted.
    fn finds(&self, cx: &gpui::App) -> bool {
        self.state.read(cx).page_playlist().is_some()
    }

    fn key_pressed(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if key.key == "escape" && !key.modifiers.modified() {
            if self.full_open {
                self.leave_full(window, cx);
            } else if self.expanded && !self.docked {
                self.expanded = false;
                cx.notify();
            } else {
                return;
            }
            return cx.stop_propagation();
        }
        let field = self.find.read(cx).focus_handle().is_focused(window)
            || self.search.read(cx).is_typing(window, cx);
        let bare = self.focus.is_focused(window) || self.full.read(cx).is_focused(window);
        let pressed = shortcut(key, cfg!(target_os = "macos"), field, !bare && !field);
        if let Some(pressed) = pressed {
            self.press(pressed, window, cx);
            cx.stop_propagation();
        }
    }

    fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.notices += 1;
        let this_one = self.notices;
        self.notice = Some(text.into());
        self.noticing = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.notices == this_one {
                    shell.noticing = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Shell {
    fn chooser(cx: &Context<Self>) -> page::OnChoose {
        let shell = cx.entity().downgrade();
        Rc::new(move |choice, window, cx| {
            let _ = shell.update(cx, |shell, cx| shell.choose(choice, window, cx));
        })
    }

    /// The page, with what floats over its top.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let up = |on: bool| if on { 1. } else { 0. };
        let Placement {
            docked,
            width,
            reserved,
            panel,
            ..
        } = self.placement;
        let insets = Insets {
            left: reserved + Space::GUTTER,
            right: panel + Space::GUTTER,
        };
        // An artist's picture runs on beneath the rail, to the window's edge. Only a docked
        // sidebar, which is a column of its own, begins it further in.
        let hero_left = Size::SIDEBAR_WIDTH * docked;
        let hero_width = width - hero_left - panel;

        let shell = cx.entity().downgrade();
        let choose = Self::chooser(cx);

        let header = {
            let state = self.state.read(cx);
            state.page.as_ref().and_then(|page| page.artist.clone())
        };
        Hero::show(&mut self.hero, header.as_ref(), window, cx);

        let on_browse = {
            let shell = shell.clone();
            Rc::new(move |route, window: &mut Window, cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.go(Destination::Page(route), window, cx)
                });
            })
        };
        let landing = if self.at(cx) == Route::Search.raw_value() {
            self.search.update(cx, |search, cx| {
                search.landing(insets, width, &theme, on_browse, cx)
            })
        } else {
            Vec::new()
        };

        let key = self.at(cx);
        let settings_page = if key == Route::Settings.raw_value() {
            settings::page(&self.state, insets, &choose, &theme, window, cx)
        } else {
            Vec::new()
        };
        let artwork = {
            let settings = self.state.read(cx).settings.as_ref();
            let wanted = settings.is_none_or(|settings| settings.artwork_background);
            let song = self.player.read(cx).song.as_ref().filter(|_| wanted);
            song.and_then(|song| song.thumbnail.clone())
        };
        self.backdrop.show(artwork.as_deref(), window, cx);
        let hero_here = up(self.hero.is_some() && self.state.read(cx).loading().is_none());
        let hero_shown = follow(
            SharedString::from(format!("hero-{key}")),
            hero_here,
            Motion::Backdrop,
            window,
            cx,
        );

        let state = self.state.read(cx);
        let (loading, failed) = (state.loading().is_some(), state.failed().is_some());
        let place = Place::parse(&key);
        let settled = !loading && !failed;
        // As on the Mac: a page the sidebar leads to has no Back; one opened from another does.
        let own = place.as_ref().is_some_and(Place::is_liked_music);
        let can_go_back = matches!(place, Some(Place::Entity { .. }))
            && !own
            && (!state.history.is_empty() || !settled && !state.route.is_empty());
        let title: SharedString = match &place {
            Some(Place::Entity { title, .. }) => state
                .page
                .as_ref()
                .filter(|page| settled && !page.title.is_empty())
                .map_or(title, |page| &page.title)
                .clone()
                .into(),
            Some(Place::Search { .. }) => "Search".into(),
            Some(place) => sidebar::title(place).into(),
            None => "Goosic".into(),
        };
        // An artist's page opens on its hero, from the moment it is asked for.
        let is_artist = matches!(
            &place,
            Some(Place::Entity {
                entity: EntityReference::Artist(_),
                ..
            })
        ) && !failed
            && (loading || header.is_some());
        let on_search = matches!(
            &place,
            Some(Place::Search { .. } | Place::Route(Route::Search))
        );
        let on_landing = place == Some(Place::Route(Route::Search));
        let on_settings = place == Some(Place::Route(Route::Settings));
        // What only an account has, with no account to ask or one whose session has ended.
        let wants_account = place.as_ref().is_some_and(Place::needs_account)
            && (!state.signed_in() || state.session_expired);
        let is_collection = matches!(
            &place,
            Some(Place::Entity {
                entity: EntityReference::Album(_) | EntityReference::Playlist(_),
                ..
            })
        );
        let artist_hero = self.hero.as_ref().filter(|_| settled);
        let tint = blend(Hero::tint(None), Hero::tint(artist_hero), hero_shown);
        let page_theme = if is_artist {
            page_theme(&theme, tint)
        } else {
            theme.clone()
        };
        let hero_height = px(hero::height(f32::from(hero_width).into()) as f32);
        let scrolled = -self.scroll.offset().y;

        self.sight.show(&key, window.viewport_size().height);
        let (tracks, rows) = state.listed_rows();
        let entity = match &place {
            Some(Place::Entity { entity, .. }) if state.signed_in() => Some(entity),
            _ => None,
        };
        let (kept, busy) = match entity {
            Some(EntityReference::Playlist(id))
                if !state.owns_playlist(id) && !state.is_liked_playlist(id) =>
            {
                (Some(state.is_saved(id)), state.is_changing(id))
            }
            Some(EntityReference::Artist(id)) => {
                (Some(state.is_subscribed(id)), state.is_changing(id))
            }
            _ => (None, false),
        };
        let find = self
            .finds(cx)
            .then(|| (&self.find, state.track_order.label()));
        let player = self.player.read(cx);
        let current = player
            .song
            .as_ref()
            .map(|song| (song.video_id.as_str(), player.is_playing()));
        let showing = place
            .as_ref()
            .zip(state.page.as_ref())
            .map(|(place, page)| Showing {
                place,
                page,
                tracks: &tracks,
                rows: &rows,
                sight: &self.sight,
                kept,
                busy,
                find,
                count: state.song_count(),
                has_more: page.truncated || state.next_cursor.is_some(),
                current,
                queued: state.page_is_queued() && player.can_toggle(),
                insets,
                width,
                scale: window.scale_factor(),
            });
        let showing = showing.filter(|showing| {
            let library = matches!(showing.place, Place::Library(_));
            settled && !wants_account && (library || !showing.page.is_empty())
        });

        let query = match &place {
            Some(Place::Search { query, .. }) => query.clone(),
            _ => String::new(),
        };
        let subtitle = theme.text(TextRole::PageSubtitle);
        let mut wants_more = false;
        let mut sections = Vec::new();
        if is_artist {
            sections.push(
                div()
                    .pl(hero_left)
                    .pr(panel)
                    .child(page::artist(
                        &title,
                        showing.as_ref(),
                        hero_height,
                        &choose,
                        &page_theme,
                    ))
                    .into_any_element(),
            );
        }
        sections.extend(match &showing {
            _ if on_landing => landing,
            _ if on_settings => settings_page,
            _ if wants_account && !loading => {
                let ended = state.session_expired;
                let (title, detail, label) = if ended {
                    (
                        "Your session ended",
                        "Sign in again to see your library.",
                        "Sign In Again…",
                    )
                } else {
                    (
                        "Sign in to see this",
                        "Your liked music, playlists and history come from your YouTube Music \
                         account.",
                        "Sign In with Google…",
                    )
                };
                let sign_in = cx.listener(move |shell: &mut Shell, _, _, cx| {
                    shell.ask(cx, |state| {
                        let _ = if ended {
                            state.sign_in_again()
                        } else {
                            state.sign_in()
                        };
                    })
                });
                vec![page::message(
                    title.into(),
                    detail.into(),
                    Some(
                        Button::new("page-sign-in", label)
                            .style(ButtonStyle::Primary)
                            .disabled(state.account_busy())
                            .on_click(sign_in)
                            .into_any_element(),
                    ),
                    insets,
                    &page_theme,
                )]
            }
            _ if loading => page::loading(place.as_ref(), insets),
            Some(showing) => {
                let left = self.scroll.max_offset().y + self.scroll.offset().y;
                wants_more = state.next_cursor.is_some()
                    && !state.loading_more()
                    && !state.refreshing()
                    && !state.more_failed()
                    && left < LOAD_AHEAD;
                page::loaded(showing, &choose, &page_theme)
            }
            None if failed => {
                let what = if title.is_empty() {
                    "This page"
                } else {
                    &title
                };
                vec![page::message(
                    format!("{what} didn't load").into(),
                    "Check your connection, then try again.".into(),
                    Some(
                        Button::new("retry", "Try again")
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.state.update(cx, |state, cx| {
                                    let _ = state.retry_page();
                                    cx.notify();
                                });
                            }))
                            .into_any_element(),
                    ),
                    insets,
                    &page_theme,
                )]
            }
            // An artist whose music is unavailable can still be read about.
            None if is_artist => Vec::new(),
            None if on_search => vec![page::message(
                "No results".into(),
                format!("Nothing matched “{query}”. Check the spelling or try fewer words.").into(),
                None,
                insets,
                &page_theme,
            )],
            None => vec![page::message(
                "Nothing here yet".into(),
                format!("{title} came back empty.").into(),
                None,
                insets,
                &page_theme,
            )],
        });
        if state.more_failed() {
            sections.push(
                div()
                    .pl(insets.left)
                    .child(
                        Button::new("retry-more", "Couldn't load more. Try again")
                            .on_click(cx.listener(|shell, _, _, cx| shell.load_more(cx))),
                    )
                    .into_any_element(),
            );
        }
        let about = self
            .about_open
            .then(|| state.page.as_ref().filter(|page| page.artist.is_some()))
            .flatten()
            .map(|page| {
                // Under its button: the row is 72 high, 30 above the hero's foot, and About is
                // the first of three.
                let button = hero_left + hero_width / 2. - px(85.);
                let foot = hero_height - scrolled - px(30. + 36. - 23. - 8.);
                let shell = shell.clone();
                Popover::new("about-popover", format!("About {title}"))
                    .anchor(gpui::point(button - px(222.), foot))
                    .child(page::about(
                        page,
                        // Down to the window's edge, so it stays under its button.
                        (window.viewport_size().height - foot - px(40.)).clamp(px(160.), px(440.)),
                        &theme,
                    ))
                    .on_dismiss(move |window, cx| {
                        let _ = shell.update(cx, |shell, cx| {
                            shell.about_open = false;
                            window.focus(&shell.focus, cx);
                            cx.notify();
                        });
                    })
            });
        if wants_more {
            cx.defer_in(window, |shell, _, cx| {
                let state = shell.state.read(cx);
                if !state.loading_more() && state.loading().is_none() {
                    shell.load_more(cx);
                }
            });
        }

        // The picture stays in place while the page scrolls over it and dissolves into the
        // artist's colour, which darkens further down.
        let backdrop = is_artist.then(|| {
            let art = artist_hero
                .and_then(|hero| hero.image.clone())
                .map_or(Artwork::Empty, |image| Artwork::Image(image.into()));
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(tint)
                .child(
                    div()
                        .absolute()
                        .top(hero_height)
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(gpui::black().opacity(0.), 0.),
                            linear_color_stop(gpui::black().opacity(0.55), 1.),
                        )),
                )
                .child(
                    div()
                        .pl(hero_left)
                        .opacity(hero_shown)
                        .child(decor::hero_backdrop(
                            art,
                            artist_hero.is_some_and(|hero| hero.portrait),
                            (hero_width, hero_height),
                            visibility(scrolled, hero_height),
                            tint,
                            &page_theme,
                        )),
                )
        });
        let top = if is_artist {
            px(0.)
        } else if on_search {
            search::header()
        } else {
            Size::TITLE_BAR + Space::XL
        };
        let mut scroller = ScrollView::new("page", title.clone())
            .track(self.scroll.clone())
            .content_insets(top, goosic_gpui_kit::scroll::default_bottom_inset());
        // The song's artwork behind the page has no one colour the edge could fade to.
        let art_behind = (!is_artist)
            .then(|| {
                let tint = theme.colors.background.opacity(backdrop::tint(theme.dark));
                self.backdrop.layer(tint)
            })
            .flatten();
        scroller = if is_artist || art_behind.is_some() {
            scroller.fade_edges(false)
        } else {
            scroller.under_title_bar()
        };
        let names_itself =
            names_itself(is_artist, is_collection, failed, wants_account, on_landing);
        let page = focus_region(div().id("page-region"), 1)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .text_color(page_theme.colors.text_primary)
            .children(art_behind)
            .children(backdrop)
            .child(themed(
                page_theme.clone(),
                div().size_full().child(
                    scroller.child(
                        div()
                            // What a page keeps, such as how far each shelf has scrolled and whether
                            // it has arrived, is that page's own.
                            .id(SharedString::from(format!("page-{key}")))
                            .flex()
                            .flex_col()
                            .gap(Space::SHELF_GAP)
                            .when(!names_itself && !title.is_empty(), |page| {
                                page.child(
                                    div()
                                        .pl(insets.left)
                                        .child(Heading::new("page-title", title.clone(), 1))
                                        .when(on_search, |heading| {
                                            heading.child(
                                                div()
                                                    .text_size(subtitle.size)
                                                    .line_height(subtitle.line_height)
                                                    .text_color(subtitle.color)
                                                    .child(format!("Results for “{query}”")),
                                            )
                                        }),
                                )
                            })
                            .children(sections),
                    ),
                ),
            ));

        // Back stands after the button that expands the rail.
        let beside_menu =
            (sidebar::rail_button(window) + Size::MIN_HIT_TARGET + Space::S) * (1. - docked);
        let title_bar = frame::drag_band("title-band", window, cx).when(can_go_back, |bar| {
            bar.child(
                div()
                    .absolute()
                    .top((Size::TITLE_BAR - Size::CONTROL_HEIGHT) / 2.)
                    .left(insets.left.max(beside_menu))
                    .child(frame::on_band(themed(
                        page_theme,
                        IconButton::new("back", Icon::Back, "Back")
                            .style(ButtonStyle::Glass)
                            .on_click(cx.listener(|shell, _, _, cx| shell.back(cx))),
                    ))),
            )
        });

        div()
            .size_full()
            .child(page)
            .child(title_bar)
            .when(on_search, |root| {
                root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(reserved)
                        .w(self.placement.visible())
                        .child(self.search.clone()),
                )
            })
            .children(about)
            .into_any_element()
    }

    /// The player and the sidebar, over the page.
    fn controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Placement {
            form,
            docked,
            floated,
            reserved,
            ..
        } = self.placement;
        let shell = cx.entity().downgrade();
        let choose = Self::chooser(cx);
        let place = Place::parse(&self.at(cx));
        let on_open = {
            let shell = shell.clone();
            Rc::new(move |to, window: &mut Window, cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| shell.go(to, window, cx));
            })
        };
        let on_account = {
            let choose = choose.clone();
            // Clear of the row it belongs to, and opening upwards.
            let row = if form == Form::Docked {
                px(63.)
            } else {
                px(63.) + Size::SIDEBAR_INSET
            };
            Rc::new(move |window: &mut Window, cx: &mut gpui::App| {
                let at = gpui::point(
                    Size::SIDEBAR_INSET + Space::S,
                    window.viewport_size().height - row,
                );
                choose(Choice::Menu(Kind::Account, at, true), window, cx)
            })
        };
        let on_menu = Rc::new(move |_: &mut Window, cx: &mut gpui::App| {
            let _ = shell.update(cx, |shell, cx| {
                shell.expanded = !shell.expanded;
                cx.notify();
            });
        });

        let available = self.placement.available();
        let player = focus_region(div().id("player-region"), 2)
            .absolute()
            .bottom(Size::PLAYER_BOTTOM_CLEARANCE)
            .left(reserved + Size::PLAYER_SIDE_CLEARANCE)
            .w(available)
            .flex()
            .justify_center()
            .child(PlayerBar {
                player: self.player.clone(),
                state: self.state.clone(),
                available,
                volume_open: self.volume_open.clone(),
                panel: self.panel,
                choose,
            });

        // The rail is there until a wider form has taken its place.
        let forms = [
            (Form::Rail, 1. - docked.max(floated)),
            (Form::Docked, docked),
            (Form::Overlay, floated),
        ];
        let sidebars = forms.map(|(form, shown)| {
            (shown > 0.).then(|| Sidebar {
                form,
                shown,
                width: Size::SIDEBAR_WIDTH,
                current: place.clone(),
                who: Who::of(self.state.read(cx)),
                scale: window.scale_factor(),
                on_open: on_open.clone(),
                on_menu: on_menu.clone(),
                on_account: on_account.clone(),
            })
        });

        div()
            .size_full()
            .child(player)
            .when(form == Form::Overlay, |root| {
                root.child(
                    div()
                        .id("sidebar-dismiss")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude()
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.expanded = false;
                            cx.notify();
                        })),
                )
            })
            .children(sidebars.into_iter().flatten())
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let width = window.viewport_size().width;
        (self.docked, self.expanded) = after_resize(width, self.docked, self.expanded);
        let form = match (self.docked, self.expanded) {
            (true, true) => Form::Docked,
            (false, true) => Form::Overlay,
            (_, false) => Form::Rail,
        };
        let up = |on: bool| if on { 1. } else { 0. };
        let docked = up(form == Form::Docked);
        let docked = follow("sidebar-docks", docked, Motion::PanelSwap, window, cx);
        let floated = up(form == Form::Overlay);
        let floated = follow("sidebar-floats", floated, Motion::Popup, window, cx);
        // The overlay floats over the page; only a docked panel or the rail pushes it in, and the
        // page and the player glide with it.
        let rail = Size::SIDEBAR_INSET + Size::SIDEBAR_RAIL;
        let reserved = rail + (Size::SIDEBAR_WIDTH - rail) * docked;
        // Lyrics and Up Next take room beside the page, or float over it in a narrow window.
        self.last_panel = self.panel.unwrap_or(self.last_panel);
        let side_open = up(self.panel.is_some());
        let side_open = follow("side-opens", side_open, Motion::PanelSwap, window, cx);
        let floats = width < Size::NARROW_BELOW;
        let panel = if floats {
            px(0.)
        } else {
            Size::SIDE_PANEL * side_open
        };
        let full_shown = up(self.full_open);
        let full_shown = follow(
            "full-slides",
            full_shown,
            Motion::FullPlayerSlide,
            window,
            cx,
        );
        let noticed = up(self.noticing);
        let noticed = follow("notice-rises", noticed, Motion::Notice, window, cx);
        self.placement = Placement {
            form,
            docked,
            floated,
            width,
            reserved,
            panel,
        };
        let available = self.placement.available();
        let choose = Self::chooser(cx);
        // What was hidden has not been painted since, so it cannot be replayed as it comes back.
        // A replayed view is also missing from what a screen reader is told, so with one listening
        // nothing is replayed.
        let covered = full_shown >= 1.;
        let uncovered = std::mem::replace(&mut self.covered, covered) && !covered;
        let replays = !uncovered && !window.is_a11y_active();
        let layer = move |layer: &Entity<Layer>| {
            let whole = StyleRefinement::default()
                .absolute()
                .top_0()
                .left_0()
                .size_full();
            if replays {
                layer.clone().cached(whole).into_any_element()
            } else {
                let mut whole_div = div();
                *whole_div.style() = whole;
                whole_div.child(layer.clone()).into_any_element()
            }
        };
        let side = (side_open > 0.).then_some(self.last_panel).map(|panel| {
            let player = if available < Size::PLAYER_SINGLE_ROW_MINIMUM {
                Size::PLAYER_STACKED_HEIGHT
            } else {
                Size::PLAYER_HEIGHT
            };
            let pick = choose.clone();
            let content = match panel {
                Panel::Lyrics => fades("side-lyrics", self.lyrics.clone()),
                Panel::UpNext => fades("side-queue", self.queue.clone()),
            };
            let picker = Segmented::new(
                "side-panel",
                "Panel",
                vec!["Lyrics".into(), "Up Next".into()],
                usize::from(panel == Panel::UpNext),
            )
            .on_select(move |index, window, cx| {
                let choice = match (index, panel) {
                    (0, Panel::UpNext) => Choice::Lyrics,
                    (1, Panel::Lyrics) => Choice::UpNext,
                    _ => return,
                };
                pick(choice, window, cx)
            });
            focus_region(div().id("side-panel-region"), 3)
                .role(gpui::Role::Complementary)
                .aria_label(match panel {
                    Panel::Lyrics => "Lyrics",
                    Panel::UpNext => "Up Next",
                })
                .absolute()
                .w(Size::SIDE_PANEL)
                .map(|side| {
                    if floats {
                        // Clear of the player, whose button closes it.
                        side.top(Size::TITLE_BAR)
                            .right(Size::SIDEBAR_INSET - Space::XL * (1. - side_open))
                            .opacity(side_open)
                            .bottom(player + Size::PLAYER_BOTTOM_CLEARANCE * 2.)
                            .rounded(Radius::SIDEBAR)
                            .overflow_hidden()
                            .pt(Space::L)
                    } else {
                        side.top_0()
                            .right(Size::SIDE_PANEL * (side_open - 1.))
                            .bottom_0()
                            .pt(Size::TITLE_BAR)
                    }
                })
                .occlude()
                .child(glass_surface(
                    if floats {
                        Glass::SidebarOverlay
                    } else {
                        Glass::SidePanel
                    },
                    &theme,
                ))
                .when(!floats, |side| {
                    side.child(frame::drag_band("queue-band", window, cx))
                })
                .child(
                    div()
                        .relative()
                        .size_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .justify_center()
                                .pb(Space::M)
                                .child(picker),
                        )
                        .child(div().flex_1().min_h_0().child(content)),
                )
        });
        if full_shown == 0. && !self.full_open {
            self.full.update(cx, |full, cx| full.rest(window, cx));
        }
        // Up from the window's foot and back down, as one piece.
        let full = (full_shown > 0.).then(|| {
            div()
                .absolute()
                .left_0()
                .top(window.viewport_size().height * (1. - full_shown))
                .size_full()
                .child(self.full.clone())
        });
        focus_navigation(
            div()
                .image_cache(Covers::shared(cx))
                .id("shell")
                .track_focus(&self.focus),
        )
        .on_key_down(cx.listener(Self::key_pressed))
        .size_full()
        .relative()
        .overflow_hidden()
        .bg(theme.colors.background)
        .text_color(theme.colors.text_primary)
        .font_family(".SystemUIFont")
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // Kept as it was, and neither seen nor reached, under the full player.
                .when(covered, |under| under.invisible())
                .child(layer(&self.page_layer))
                .children(side)
                .child(layer(&self.controls_layer)),
        )
        .children(full)
        .child(self.menus.clone())
        .children(self.dialog.clone())
        .children(
            self.notice
                .clone()
                .filter(|_| noticed > 0.)
                .map(|text| Toast::new("notice", text).shown(noticed)),
        )
        .children(frame::caption(window, &theme))
        .children(frame::edges(window, &theme))
    }
}

/// One face of a panel, fading in as it takes the other's place.
fn fades(id: &'static str, content: impl IntoElement) -> AnyElement {
    arrive(id, px(0.), content).fills().into_any_element()
}

/// Whether a page shows its own name, in its hero or its search field, so the shell adds no heading.
/// An album or playlist that asks for an account in place of its hero still needs one.
fn names_itself(
    artist: bool,
    collection: bool,
    failed: bool,
    wants_account: bool,
    landing: bool,
) -> bool {
    artist || collection && !failed && !wants_account || landing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collection_asking_for_an_account_keeps_its_heading() {
        // Liked Music, signed out: the sign-in message stands where its hero would be.
        assert!(!names_itself(false, true, false, true, false));
        // Its hero names it once it can show.
        assert!(names_itself(false, true, false, false, false));
        assert!(!names_itself(false, true, true, false, false));
        assert!(names_itself(true, false, false, true, false));
        assert!(!names_itself(false, false, false, true, false));
    }

    #[test]
    fn the_sidebar_choice_holds_until_the_window_crosses_the_docking_width() {
        // Widening past the breakpoint expands; narrowing past it returns to the rail.
        assert_eq!(after_resize(px(1008.), false, false), (true, true));
        assert_eq!(after_resize(px(1007.), true, true), (false, false));
        // On one side of it, a collapse and an open overlay are both kept.
        assert_eq!(after_resize(px(1300.), true, false), (true, false));
        assert_eq!(after_resize(px(700.), false, true), (false, true));
    }
}

//! The window's root: the page as wide as the window, with the sidebar and the player floating
//! over it. It holds what only the window knows (its width, whether the sidebar is open, how far the
//! page has scrolled), reads everything else from `ShellState`, and carries out its orders.

use std::rc::Rc;
use std::time::Duration;

use goosic_gpui::state::{Place, ShellState, WayBackText};
use goosic_gpui_kit::decor::{HeroName, HERO_SIDE};
use goosic_gpui_kit::motion::{arrive, follow};
use goosic_gpui_kit::{
    focus_navigation, focus_region, glass_surface, song_has_focus, system, themed, tokens, Button,
    ButtonStyle, Glass, GlassJoin, Heading, Icon, IconButton, Motion, Origin, Popover, Radius,
    ReturnMenu, ScrollView, Segmented, Sight, Size, Space, TextField, TextFieldEvent, TextRole,
    Theme, Toast, WayTo,
};
use goosic_shell_support::hero;
use goosic_shell_support::navigation::{EntityReference, Route};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, FocusHandle, Pixels, ScrollHandle,
    SharedString, StyleRefinement, Subscription, WeakEntity, Window,
};

use crate::appearance;
use crate::backdrop::{self, Backdrop};
use crate::bleed::{Bleed, Cut};
use crate::carry::{Carried, Landing};
use crate::covers::Covers;
use crate::dialog::{Ask, Dialog};
use crate::frame;
use crate::full_player::FullPlayer;
use crate::hero::{self as artist_hero, over_colours, over_glass, page_theme, photo_theme};
use crate::lyrics_view::LyricsView;
use crate::menus::{From as Of, Kind, Menus};
use crate::page::{self, Choice, Insets, Showing};
use crate::page_art::{self, Behind, Room};
use crate::player::Player;
use crate::player_bar::PlayerBar;
use crate::queue_panel::QueuePanel;
use crate::quick_actions::{self, QuickActions};
use crate::search::{self, Search};
use crate::session::{Notice, Session};
use crate::settings;
use crate::shortcuts::{shortcut, Shortcut};
use crate::sidebar::{self, edit_pins, Destination, Form, PinEdit, RailPlace, Sidebar, Who};
use goosic_shell_support::sidebar_pins::{PinKey, PinScope, LIMIT};

/// How long a notice stays.
const NOTICE: Duration = Duration::from_secs(4);
/// How far from the end of the page the next part is asked for.
const LOAD_AHEAD: Pixels = px(600.);
/// How far one press of a key moves the song.
const SKIP: f64 = 10.;

/// What the panel beside the page shows, and the full and mini players' own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Lyrics,
    UpNext,
}

/// What the page shows of the player. The rest moves with every sample and is the bar's to follow.
#[derive(Default, PartialEq, Eq)]
struct Playing {
    song: Option<(String, Option<String>)>,
    artwork_request: u64,
    playing: bool,
    can_toggle: bool,
}

impl Playing {
    fn of(player: &Player) -> Self {
        let mut playing = Self::default();
        playing.refresh(player);
        playing
    }

    fn refresh(&mut self, player: &Player) -> bool {
        self.update(
            player
                .song
                .as_ref()
                .map(|song| (song.video_id.as_str(), song.thumbnail.as_deref())),
            player.artwork_request(),
            player.is_playing(),
            player.can_toggle(),
        )
    }

    /// Compare borrowed metadata before taking ownership. A progress sample normally
    /// leaves all four page inputs unchanged, and scalar changes need no song copy.
    fn update(
        &mut self,
        song: Option<(&str, Option<&str>)>,
        artwork_request: u64,
        playing: bool,
        can_toggle: bool,
    ) -> bool {
        let song_changed = self
            .song
            .as_ref()
            .map(|(id, picture)| (id.as_str(), picture.as_deref()))
            != song;
        if song_changed {
            self.song = song.map(|(id, picture)| (id.to_owned(), picture.map(str::to_owned)));
        }
        let changed = song_changed
            || self.artwork_request != artwork_request
            || self.playing != playing
            || self.can_toggle != can_toggle;
        self.artwork_request = artwork_request;
        self.playing = playing;
        self.can_toggle = can_toggle;
        changed
    }
}

pub struct Shell {
    session: Entity<Session>,
    state: Entity<ShellState>,
    player: Entity<Player>,
    /// What the page was last built from.
    playing: Playing,
    /// Album pages only rebuild when their visible ordinal or minutes change.
    /// The page the scroll position belongs to.
    shown: String,
    /// The picture of the album, playlist or artist on screen.
    art: Bleed,
    about_open: bool,
    /// What an open menu, dialog or search is drawn in. Kept while it closes, when the page may be
    /// another.
    float_theme: Option<Theme>,
    docked: bool,
    expanded: bool,
    volume_open: Entity<bool>,
    /// Whether the circle beside the player is open, and what it last led back to: it still shows
    /// that while it leaves.
    way_back_open: Entity<bool>,
    /// The ways back as they were last shown, for the circle while it goes.
    ways_back_last: Vec<WayBackText>,
    panel: Option<Panel>,
    queue: Entity<QueuePanel>,
    lyrics: Entity<LyricsView>,
    search: Entity<Search>,
    menus: Entity<Menus>,
    dialog: Option<Entity<Dialog>>,
    quick: Option<Entity<QuickActions>>,
    /// What has been closed and is still to be seen leaving, under whatever took its place.
    leaving: Vec<gpui::AnyView>,
    quick_return: Option<FocusHandle>,
    full: Entity<FullPlayer>,
    full_open: bool,
    /// What the side panel last showed, drawn while it closes.
    last_panel: Panel,
    backdrop: Backdrop,
    backgrounds: Entity<crate::backgrounds::Backgrounds>,
    /// The file being dragged over the window, from outside Goosic.
    dropping: Option<std::path::PathBuf>,
    /// The pin being dragged over a page, which letting go of it there takes out of the sidebar.
    unpinning: Option<(PinScope, PinKey, SharedString)>,
    /// Finds a song in the playlist on screen.
    find: Entity<TextField>,
    /// Memory only, scoped to one verified account and Library tab.
    library_find: Entity<TextField>,
    library_order: crate::library_order::LibraryOrder,
    library_matches: crate::library_order::LibraryMatches,
    library_return: Option<crate::library_return::LibraryReturn<(uuid::Uuid, u64)>>,
    library_find_scope: Option<(goosic_gpui::state::Section, uuid::Uuid)>,
    /// What the theme was last made from: the system's own appearance and the settings.
    system_dark: bool,
    themed_by: (String, bool),
    scroll: ScrollHandle,
    sight: Sight,
    placement: Placement,
    rail_place: RailPlace,
    page_layer: Entity<Layer>,
    bar_layer: Entity<Layer>,
    sidebar_layer: Entity<Layer>,
    /// Whether the page's words were light on its cover's colour when it was last drawn, if it had one.
    light_words: Option<bool>,
    /// The full player hid all of them in the last frame.
    covered: bool,
    /// Whether the window has the Windows shell's buttons and not the Mac's.
    #[cfg(target_os = "macos")]
    previews_windows: bool,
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
    /// How far the sidebar's glass has gathered into the rail.
    gathered: f32,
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

/// A part of the window drawn again only when the shell itself changes, or for the player's bar the
/// player, whose samples come about twice a second while music plays. Lyrics sung word by word
/// and the full player's colours move many times a second, and what stands beside or beneath them
/// is replayed as it was instead of being built and laid out for each of their frames.
struct Layer {
    shell: WeakEntity<Shell>,
    draw: fn(&mut Shell, &mut Window, &mut Context<Shell>) -> AnyElement,
    #[cfg(test)]
    built: usize,
    _heard: Vec<Subscription>,
}

impl Layer {
    fn new(
        draw: fn(&mut Shell, &mut Window, &mut Context<Shell>) -> AnyElement,
        player: Option<&Entity<Player>>,
        cx: &mut Context<Shell>,
    ) -> Entity<Self> {
        let shell = cx.entity();
        cx.new(|cx| {
            let mut heard = vec![cx.observe(&shell, |_, _, cx| cx.notify())];
            heard.extend(player.map(|player| cx.observe(player, |_, _, cx| cx.notify())));
            Self {
                shell: shell.downgrade(),
                draw,
                #[cfg(test)]
                built: 0,
                _heard: heard,
            }
        })
    }
}

impl Render for Layer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.built += 1;
        }
        let draw = self.draw;
        let drawn = self.shell.update(cx, |shell, cx| draw(shell, window, cx));
        div().relative().size_full().children(drawn.ok())
    }
}

/// Whether the way back has room at the player's left. Where the player would have to stack its
/// buttons to make some, it stands over the player's left end instead.
fn way_back_stands_beside(available: Pixels) -> bool {
    !Size::player_stacks(available - ReturnMenu::CIRCLE - ReturnMenu::GAP)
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

impl Shell {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (state, player) = {
            let running = session.read(cx);
            (running.state.clone(), running.player.clone())
        };
        let shown = state.read(cx).route.clone();
        let volume_open = cx.new(|_| false);
        let way_back_open = cx.new(|_| false);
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
        let library_find =
            cx.new(|cx| TextField::new(cx, "Find in Library", "Find in this section"));
        let library_find_scope = Self::library_scope(state.read(cx));
        let backgrounds = crate::backgrounds::Backgrounds::shared(cx);

        let system_dark = appearance::system_dark(window);
        let initial_settings = state.read(cx).settings.clone();
        let theme = appearance::theme(system_dark, initial_settings.as_ref(), cx);
        let themed_by = initial_settings.map_or_else(
            || ("system".into(), false),
            |settings| (settings.theme, settings.reduce_motion),
        );
        cx.set_global(theme);
        appearance::dress_windows(state.read(cx).settings.as_ref(), cx);
        let subscriptions = vec![
            cx.observe(&state, |shell, _, cx| shell.state_changed(cx)),
            cx.observe(&backgrounds, |_, _, cx| cx.notify()),
            cx.observe_global::<crate::preferences::Kept>(|shell, cx| {
                let by_title = crate::preferences::Preferences::get(cx).library_by_title;
                shell.sort_library(by_title, cx);
            }),
            cx.observe(&player, |shell, player, cx| {
                let changed = shell.playing.refresh(player.read(cx));
                // Debug mode's line in Settings is about the samples themselves.
                let counted = crate::preferences::Preferences::get(cx).debug_mode
                    && shell.at(cx) == Route::Settings.raw_value();
                if changed || counted {
                    cx.notify();
                }
            }),
            cx.subscribe(&session, |shell, _, notice: &Notice, cx| {
                shell.say(notice.0.clone(), cx);
            }),
            cx.observe(&volume_open, |_, _, cx| cx.notify()),
            cx.observe(&way_back_open, |_, _, cx| cx.notify()),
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
            cx.subscribe_in(&library_find, window, |shell, field, event, window, cx| {
                if !shell.can_find_library(cx) {
                    field.update(cx, |field, cx| field.set_text("", cx));
                    return;
                }
                match event {
                    TextFieldEvent::Submitted(_) => return,
                    TextFieldEvent::Cancelled => {
                        if field.read(cx).text().is_empty() {
                            shell.take_focus(window, cx);
                        }
                        field.update(cx, |field, cx| field.set_text("", cx));
                    }
                    TextFieldEvent::Changed(_) => {}
                }
                shell.sight.invalidate_measurements();
                shell.scroll.set_offset(gpui::point(px(0.), px(0.)));
                cx.notify();
            }),
            cx.observe(&search, |_, _, cx| cx.notify()),
            #[cfg(not(target_os = "macos"))]
            cx.observe_global::<crate::updater::Updates>(|_, cx| cx.notify()),
            cx.observe_global::<crate::announcements::Notices>(|_, cx| cx.notify()),
            cx.observe_global::<crate::accessibility::System>(|shell, cx| shell.retheme(cx)),
            // Mac's native power observer updates the application theme even if only Mini is open.
            #[cfg(not(target_os = "macos"))]
            cx.observe_global::<crate::power::Power>(|shell, cx| shell.retheme(cx)),
            cx.observe_global::<crate::graphics::Graphics>(|_, cx| cx.notify()),
            cx.observe_window_activation(window, |shell, window, cx| {
                if window.is_window_active() {
                    crate::accessibility::again(cx);
                    crate::power::again(cx);
                    // Goosic may have been open since before Christmas.
                    shell.greet(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |shell, window, cx| {
                shell.system_dark = appearance::system_dark(window);
                shell.retheme(cx);
            }),
            cx.observe_window_bounds(window, |shell, window, cx| {
                let bounds = window.window_bounds();
                shell
                    .session
                    .update(cx, |session, _| session.remember_bounds(bounds));
            }),
            cx.on_focus_lost(window, Self::focus_lost),
        ];
        let docked = window.viewport_size().width >= Size::SIDEBAR_DOCKS_FROM;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let bar_layer = Layer::new(Self::player_bar, Some(&player), cx);
        let playing = Playing::of(player.read(cx));
        let mut shell = Self {
            session: session.clone(),
            state,
            player,
            playing,
            shown,
            art: Bleed::default(),
            about_open: false,
            float_theme: None,
            docked,
            expanded: docked,
            volume_open,
            way_back_open,
            ways_back_last: Vec::new(),
            panel: None,
            queue,
            lyrics,
            search,
            menus,
            dialog: None,
            leaving: Vec::new(),
            quick: None,
            quick_return: None,
            full,
            full_open: false,
            last_panel: Panel::Lyrics,
            backdrop: Backdrop::default(),
            backgrounds,
            dropping: None,
            unpinning: None,
            find,
            library_find,
            library_find_scope,
            library_order: crate::library_order::LibraryOrder::new(
                crate::preferences::Preferences::get(cx).library_by_title,
            ),
            library_matches: Default::default(),
            library_return: None,
            system_dark,
            themed_by,
            scroll: ScrollHandle::new(),
            sight: Sight::default(),
            rail_place: RailPlace::default(),
            placement: Placement {
                form: Form::Rail,
                docked: 0.,
                floated: 0.,
                gathered: 1.,
                width: px(0.),
                reserved: px(0.),
                panel: px(0.),
            },
            page_layer: Layer::new(Self::page, None, cx),
            bar_layer,
            sidebar_layer: Layer::new(Self::sidebar, None, cx),
            light_words: None,
            covered: false,
            #[cfg(target_os = "macos")]
            previews_windows: false,
            notice: None,
            notices: 0,
            noticing: false,
            focus,
            _subscriptions: subscriptions,
        };
        #[cfg(target_os = "macos")]
        window.on_window_should_close(cx, |window, cx| {
            crate::backgrounds::Backgrounds::shared(cx)
                .update(cx, |view, cx| view.adjust(false, cx));
            crate::mac::put_away(window);
            false
        });
        #[cfg(not(target_os = "macos"))]
        window.on_window_should_close(cx, move |window, cx| {
            let bounds = window.window_bounds();
            session.update(cx, |session, _| session.remember_bounds(bounds));
            true
        });
        // Development only: open what a press would, so a capture needs no pointer or focus.
        match std::env::var("GOOSIC_SHOW").as_deref() {
            Ok("account") => {
                let at = gpui::point(px(30.), window.viewport_size().height - px(70.));
                cx.defer_in(window, move |shell, window, cx| {
                    shell.choose(Choice::Menu(Kind::Account, at.into(), true), window, cx)
                });
            }
            Ok("who") => cx.defer_in(window, |shell, window, cx| {
                shell.choose(Choice::Ask(Ask::Who), window, cx)
            }),
            Ok("sidebar") => shell.expanded = !docked,
            Ok("queue") => shell.panel = Some(Panel::UpNext),
            Ok("lyrics") => shell.panel = Some(Panel::Lyrics),
            Ok("volume") => shell.volume_open.update(cx, |open, _| *open = true),
            Ok(
                what @ ("scrolled" | "play" | "ending" | "about" | "full" | "mini" | "more"
                | "new-playlist" | "sign-in" | "whats-new" | "changelog" | "christmas"),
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
                            shell.choose(Choice::Menu(Kind::Player, at.into(), true), window, cx)
                        }
                        "sign-in" => shell.ask(cx, |state| {
                            let _ = state.sign_in();
                        }),
                        "new-playlist" => {
                            shell.choose(Choice::Ask(Ask::NewPlaylist(None, None)), window, cx)
                        }
                        "whats-new" => shell.choose(Choice::Ask(Ask::WhatsNew), window, cx),
                        "changelog" => shell.choose(Choice::Ask(Ask::Changelog), window, cx),
                        "christmas" => shell.choose(Choice::Ask(Ask::Christmas), window, cx),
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
        if crate::whats_new::should_auto_show(
            option_env!("GOOSIC_VERSION"),
            crate::preferences::Preferences::get(cx)
                .last_seen_version
                .as_deref(),
        ) {
            cx.defer_in(window, |shell, window, cx| {
                if shell.dialog.is_none()
                    && crate::whats_new::should_auto_show(
                        option_env!("GOOSIC_VERSION"),
                        crate::preferences::Preferences::get(cx)
                            .last_seen_version
                            .as_deref(),
                    )
                {
                    crate::preferences::Preferences::change(cx, |kept| {
                        kept.last_seen_version = option_env!("GOOSIC_VERSION").map(str::to_owned);
                    });
                    shell.open_dialog(Ask::WhatsNew, window, cx);
                }
            });
        }
        // Decided once, as Goosic opens: a window that comes back from the tray, or the setting
        // being turned on, does not ask.
        if !cx.has_global::<AskWho>() {
            let wanted = crate::preferences::Preferences::get(cx).ask_who;
            cx.set_global(AskWho(wanted));
        }
        cx.defer_in(window, |shell, window, cx| shell.greet(window, cx));
        shell
    }

    /// Says Merry Christmas, once a year and only while nothing else has the listener's
    /// attention. What finds something open waits for it to close, or for the next time the
    /// window is come back to.
    fn greet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_some() || self.full_open || self.menus.read(cx).is_open() {
            return;
        }
        if crate::christmas::wish(cx) {
            return self.open_dialog(Ask::Christmas, window, cx);
        }
        if self.who_waits(cx) {
            cx.set_global(AskWho(false));
            // With no account saved there is nobody to choose between.
            let state = self.state.read(cx);
            if state.accounts.iter().any(|all| !all.accounts.is_empty()) {
                return self.open_dialog(Ask::Who, window, cx);
            }
        }
        if let Some(news) = crate::announcements::Notices::waiting(cx) {
            crate::announcements::Notices::seen(&news.id, cx);
            self.open_dialog(Ask::Announcement(Box::new(news)), window, cx);
        }
    }

    /// Whether to ask who is listening, now that it is known who there is.
    fn who_waits(&self, cx: &gpui::App) -> bool {
        cx.try_global::<AskWho>().is_some_and(|ask| ask.0)
            && self.state.read(cx).account_metadata_available()
    }

    #[cfg(test)]
    pub fn state_entity(&self) -> &Entity<ShellState> {
        &self.state
    }

    #[cfg(test)]
    pub fn player_entity(&self) -> &Entity<Player> {
        &self.player
    }

    /// How many times the page, the sidebar and the player's bar have been built.
    #[cfg(test)]
    pub fn builds(&self, cx: &gpui::App) -> [usize; 3] {
        let layers = [&self.page_layer, &self.sidebar_layer, &self.bar_layer];
        layers.map(|layer| layer.read(cx).built)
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

    fn open(&mut self, place: Place, remember: bool, keep_library: bool, cx: &mut Context<Self>) {
        let key = place.key();
        self.library_return = None;
        if remember && keep_library && self.filters_library(cx) {
            let state = self.state.read(cx);
            if let Some(owner) = Self::library_visit(state).owner {
                self.library_return = Some(crate::library_return::LibraryReturn::new(
                    owner,
                    state.route.clone(),
                    key.clone(),
                    state.history.len(),
                    self.library_find.read(cx).text().to_owned(),
                ));
            }
        }
        self.state.update(cx, |state, cx| {
            // A refusal is the page's to show, with Try again.
            let _ = state.load_route(key, remember, None);
            cx.notify();
        });
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        let visit = Self::library_visit(self.state.read(cx));
        if !self
            .library_return
            .as_mut()
            .is_some_and(|bookmark| bookmark.back(&visit))
        {
            self.library_return = None;
        }
        self.state.update(cx, |state, cx| {
            if !state.stay_here() {
                let _ = state.go_back();
            }
            cx.notify();
        });
    }

    fn state_changed(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).later_is_stale() {
            self.state.update(cx, |state, cx| {
                state.read_later();
                cx.notify();
            });
        }
        if !crate::backgrounds::browsing_route(&self.at(cx)) {
            // The background can't be seen from here, so there is nothing to adjust.
            self.backgrounds
                .update(cx, |backgrounds, cx| backgrounds.adjust(false, cx));
        }
        let state = self.state.read(cx);
        let library_scope = Self::library_scope(state);
        if self.library_matches.context(
            library_scope
                .and_then(|(section, _)| state.sidebar_pin_scope().map(|owner| (section, owner))),
        ) {
            self.library_order.clear();
        }
        let return_outcome = self
            .library_return
            .as_ref()
            .map(|bookmark| bookmark.observe(&Self::library_visit(state)));
        if self.library_find_scope != library_scope {
            self.library_find_scope = library_scope;
            self.library_find
                .update(cx, |field, cx| field.set_text("", cx));
        }
        match return_outcome {
            Some(crate::library_return::Outcome::Restore) => {
                if let Some(bookmark) = self
                    .library_return
                    .take()
                    .filter(|_| library_scope.is_some())
                {
                    self.library_find
                        .update(cx, |field, cx| field.set_text(bookmark.query, cx));
                    self.sight.invalidate_measurements();
                    self.scroll.set_offset(gpui::point(px(0.), px(0.)));
                }
            }
            Some(crate::library_return::Outcome::Discard) => self.library_return = None,
            _ => {}
        }
        if self.state.read(cx).route != self.shown {
            self.shown = self.state.read(cx).route.clone();
            self.about_open = false;
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
            self.find.update(cx, |field, cx| field.set_text("", cx));
        }
        let chosen = self.state.read(cx).settings.as_ref();
        let chosen = chosen.map(|settings| (settings.theme.clone(), settings.reduce_motion));
        if chosen.is_some_and(|chosen| chosen != self.themed_by) {
            self.retheme(cx);
        }
        cx.notify();
    }

    /// Draws the windows as the system and the listener ask.
    fn retheme(&mut self, cx: &mut Context<Self>) {
        let settings = self.state.read(cx).settings.clone();
        if let Some(settings) = &settings {
            self.themed_by = (settings.theme.clone(), settings.reduce_motion);
        }
        let theme = appearance::theme(self.system_dark, settings.as_ref(), cx);
        cx.set_global(theme);
        appearance::dress_windows(settings.as_ref(), cx);
        cx.refresh_windows();
    }

    /// The page the window is about: the one asked for, or the one showing.
    fn at(&self, cx: &gpui::App) -> String {
        self.state.read(cx).at().to_owned()
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            // A page that cannot ask must not draw itself again to ask again.
            if state.load_more().is_ok() || state.more_failed() {
                cx.notify();
            }
        });
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library_return = None;
        self.state.update(cx, |state, cx| {
            let _ = state.open_search_page();
            cx.notify();
        });
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn go(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        let to = if let Destination::Pinned(owner, key, _) = &to {
            let Some(verified) = sidebar::resolve_pinned(
                self.state.read(cx),
                &crate::preferences::Preferences::get(cx).sidebar_playlist_pins,
                owner,
                key,
            ) else {
                // Even dismissing the overlay is wrong for an obsolete personal shortcut.
                return;
            };
            verified
        } else {
            to
        };
        self.library_return = None;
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
                let shown = state.loading().unwrap_or(&state.route);
                let here = shown == key
                    || matches!(&to, Destination::Pinned(..))
                        && Place::parse(shown).is_some_and(|place| to.leads_to(&place));
                if !here || state.failed().is_some() {
                    self.open(to.place(), true, false, cx);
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

    pub fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::Open(entity, title) => {
                self.leave_full(window, cx);
                self.open(Place::Entity { entity, title }, true, true, cx)
            }
            Choice::About => {
                self.about_open = true;
                cx.notify();
            }
            Choice::Background => self.adjust_background(window, cx),
            Choice::Toggle => self.player.update(cx, |player, cx| player.toggle(cx)),
            // What these ask of the player comes back as orders.
            Choice::Station(song) => self.ask(cx, |state| state.play_from_shelf(*song)),
            Choice::Row(row) => self.ask(cx, |state| row.play(state)),
            Choice::PlayPage => self.ask(cx, |state| state.play_page(false)),
            Choice::ShufflePage => self.ask(cx, |state| state.play_page(true)),
            Choice::Menu(kind, spot, above) => {
                // The player lies over the page, and stays when that goes.
                let of_player = matches!(
                    kind,
                    Kind::Player | Kind::TrackNavigation(_) | Kind::Song(_, Of::Player)
                );
                let on_page = !of_player
                    && spot.from.as_ref().is_some_and(|from| {
                        let middle = from.outline.0.center().x;
                        let page = self.sidebar_edge()..self.placement.width - self.placement.panel;
                        !self.full_open && page.contains(&middle)
                    });
                let in_full = self.full_open;
                self.menus.update(cx, |menus, cx| {
                    menus.in_full = in_full;
                    menus.open(kind, spot, above, window, cx);
                    if on_page {
                        menus.opened_on_page(cx);
                    }
                })
            }
            Choice::Ask(ask) => self.open_dialog(ask, window, cx),
            Choice::Section(section) => {
                self.library_return = None;
                self.ask(cx, |state| {
                    let _ = state.show_library_section(section);
                });
            }
            Choice::LibraryByTitle(by_title) => {
                crate::preferences::Preferences::change(cx, |kept| kept.library_by_title = by_title)
            }
            Choice::ClearLibraryFind => {
                if self.can_find_library(cx) {
                    self.library_find
                        .update(cx, |field, cx| field.set_text("", cx));
                    let focus = self.library_find.read(cx).focus_handle();
                    window.focus(&focus, cx);
                    self.sight.invalidate_measurements();
                    self.scroll.set_offset(gpui::point(px(0.), px(0.)));
                    cx.notify();
                }
            }
            Choice::Save(saved) => self.keep_page(saved, cx),
            Choice::Later(item) => self.ask(cx, |state| state.toggle_later(*item)),
            Choice::Subscribe(on) => self.keep_page(on, cx),
            Choice::Lyrics => self.toggle_panel(Panel::Lyrics, cx),
            Choice::UpNext => self.toggle_panel(Panel::UpNext, cx),
            Choice::FullPlayer if self.full_open => self.leave_full(window, cx),
            Choice::FullPlayer => self.enter_full(window, cx),
            Choice::MiniPlayer => {
                self.leave_full(window, cx);
                let anchor = window.bounds();
                self.session
                    .update(cx, |session, cx| session.open_mini(Some(anchor), cx));
            }
            // Asked only in the mini player's window, which answers it.
            Choice::MiniForm(_) => {}
            Choice::ShowMain => {}
            Choice::Settings => {
                self.leave_full(window, cx);
                self.go(Destination::Page(Route::Settings), window, cx)
            }
            #[cfg(not(target_os = "macos"))]
            Choice::Quit => self.session.update(cx, |session, cx| session.quit(cx)),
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
        if matches!(ask, Ask::NewPlaylist(..)) && !self.state.read(cx).signed_in() {
            return self.say("Sign in to make playlists.".into(), cx);
        }
        self.finish_quick(None, window, cx);
        let opener = self
            .menus
            .read(cx)
            .focus_before_dialog(window, cx)
            .map(|focus| focus.downgrade());
        let owner = window.window_handle();
        let was_full = self.full_open;
        let shell = cx.entity().downgrade();
        let closed = std::cell::Cell::new(false);
        let close = Rc::new(move |window: &mut Window, cx: &mut gpui::App| {
            if closed.replace(true) {
                return;
            }
            let _ = shell.update(cx, |shell, cx| {
                shell.dismiss_dialog(window, cx);
                if window.window_handle() == owner {
                    if let Some(opener) = opener
                        .as_ref()
                        .and_then(|focus| focus.upgrade())
                        .filter(|focus| shell.full_open == was_full && focus.is_rendered(window))
                    {
                        window.focus(&opener, cx);
                    } else {
                        shell.take_focus(window, cx);
                    }
                    shell.greet(window, cx);
                }
                // Never put this shell's focus into another window. If the owner is still
                // present, its ordinary focus-lost handler restores its visible face on redraw.
                cx.notify();
            });
        });
        let state = self.state.clone();
        // It opens out of what was pressed for it. The rest come by themselves.
        let pressed = matches!(
            ask,
            Ask::NewPlaylist(..)
                | Ask::Rename(..)
                | Ask::Delete(..)
                | Ask::SignOut(..)
                | Ask::TasteCard(..)
                | Ask::Changelog
        ) && !window.last_input_was_keyboard();
        let from = pressed.then(|| window.mouse_position());
        self.dialog = Some(cx.new(|cx| {
            let mut dialog = Dialog::new(ask, state, close, window, cx);
            dialog.opens_from(from);
            dialog
        }));
        cx.notify();
    }

    /// Closes the dialog. It is seen leaving, but is no longer in the way.
    fn dismiss_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let seen = !cx.global::<Theme>().reduce_motion && dialog.read(cx).sinks();
        let closed = dialog.clone();
        let rest = move |window: &mut Window, cx: &mut gpui::App| {
            closed.update(cx, |dialog, cx| dialog.rest(window, cx));
        };
        if seen {
            dialog.update(cx, |dialog, cx| dialog.sink(cx));
            self.see_out(dialog.into(), rest, window, cx);
        } else {
            rest(window, cx);
        }
    }

    /// Draws `view` until it has left, and then does `after`.
    fn see_out(
        &mut self,
        view: gpui::AnyView,
        after: impl FnOnce(&mut Window, &mut gpui::App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let of = view.entity_id();
        self.leaving.push(view);
        cx.spawn_in(window, async move |shell, cx| {
            cx.background_executor().timer(Motion::Fold.settles()).await;
            let _ = shell.update_in(cx, |shell, window, cx| {
                shell.leaving.retain(|view| view.entity_id() != of);
                after(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Gives the keyboard to the window itself, whichever of its faces is showing.
    fn take_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.full_open {
            self.full.update(cx, |full, cx| full.focus(window, cx));
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// What had the keyboard is no longer drawn: its page was replaced, its row was removed or
    /// scrolled away. A key would reach nothing, not even the window's own shortcuts, so the
    /// keyboard goes to the question that is open or else to the window.
    fn focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.dialog {
            Some(dialog) => dialog.update(cx, |dialog, cx| dialog.take_focus(window, cx)),
            None => match &self.quick {
                Some(quick) => quick.update(cx, |quick, cx| quick.take_focus(window, cx)),
                None => self.take_focus(window, cx),
            },
        }
    }

    fn enter_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.player.read(cx).song.is_none() {
            return self.say("Choose a song to start listening.".into(), cx);
        }
        self.full_open = true;
        self.volume_open.update(cx, |open, _| *open = false);
        self.way_back_open.update(cx, |open, _| *open = false);
        self.take_focus(window, cx);
        cx.notify();
    }

    fn leave_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.full_open, false) {
            self.take_focus(window, cx);
            cx.notify();
        }
    }

    fn local_find_scope(&self, cx: &gpui::App) -> Option<quick_actions::FindScope> {
        if self.full_open || !(self.can_find_library(cx) || self.finds(cx)) {
            return None;
        }
        quick_actions::FindScope::current(self.state.read(cx))
    }

    fn open_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog.is_some() || self.menus.read(cx).is_open() || self.quick.is_some() {
            return;
        }
        self.quick_return = window.focused(cx);
        let local_find = self.local_find_scope(cx);
        let expected = local_find.clone();
        let shell = cx.entity().downgrade();
        let finish = Rc::new(
            move |chosen: Option<quick_actions::Chosen>,
                  window: &mut Window,
                  cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| {
                    let find = quick_actions::Action::Key(Shortcut::Find);
                    let chosen = chosen.filter(|chosen| {
                        *chosen != quick_actions::Chosen::Run(find)
                            || expected.is_some() && shell.local_find_scope(cx) == expected
                    });
                    shell.finish_quick(chosen, window, cx);
                });
            },
        );
        let state = self.state.clone();
        let player = self.player.clone();
        self.quick =
            Some(cx.new(|cx| QuickActions::new(state, player, finish, local_find, window, cx)));
        cx.notify();
    }

    fn finish_quick(
        &mut self,
        chosen: Option<quick_actions::Chosen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(quick) = self.quick.take() else {
            return;
        };
        if !cx.global::<Theme>().reduce_motion {
            // It is most often what asks for this, from a key or a click it is still answering, and
            // cannot be changed until it has.
            let sinks = quick.clone();
            cx.defer(move |cx| sinks.update(cx, |quick, cx| quick.sink(cx)));
            self.see_out(quick.into(), |_, _| {}, window, cx);
        }
        if let Some(before) = self.quick_return.take() {
            window.focus(&before, cx);
        } else {
            self.take_focus(window, cx);
        }
        cx.notify();
        let action = match chosen {
            None => return,
            Some(quick_actions::Chosen::Run(action)) => action,
            Some(quick_actions::Chosen::Go(to)) => {
                self.leave_full(window, cx);
                return self.go(to, window, cx);
            }
            Some(quick_actions::Chosen::Open(entity, title)) => {
                return self.choose(Choice::Open(entity, title), window, cx);
            }
            Some(quick_actions::Chosen::Play(song)) => {
                return self.choose(Choice::Station(song), window, cx);
            }
            Some(quick_actions::Chosen::Search(query)) => {
                self.leave_full(window, cx);
                self.open_search(window, cx);
                return self
                    .search
                    .update(cx, |search, cx| search.again(&query, cx));
            }
        };
        // Recheck the live model, then take the same path as the player's own menu and keys.
        if action.available(self.state.read(cx), self.player.read(cx), cx) {
            match action {
                quick_actions::Action::Key(key) => self.press(key, window, cx),
                quick_actions::Action::Sleep(sleep) => {
                    quick_actions::set_sleep(sleep, &self.state, &self.player, cx)
                }
            }
        }
    }

    pub fn press(&mut self, pressed: Shortcut, window: &mut Window, cx: &mut Context<Self>) {
        // Native menu-bar actions must not operate the window under a question or palette.
        // System media controls have a separate, intentional path.
        if self.dialog.is_some() {
            return;
        }
        if self.quick.is_some() {
            if pressed == Shortcut::QuickActions {
                self.finish_quick(None, window, cx);
            }
            return;
        }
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
            Shortcut::QuickActions => {
                // From More, the menu has to return its focus before the palette takes it.
                cx.defer_in(window, |shell, window, cx| shell.open_quick(window, cx));
            }
            Shortcut::Search => {
                self.leave_full(window, cx);
                self.open_search(window, cx)
            }
            Shortcut::Find => {
                if self.can_find_library(cx) && !self.full_open {
                    let field = self.library_find.read(cx).focus_handle();
                    // Find belongs to the page header, not the lower collection viewport.
                    self.scroll.set_offset(gpui::point(px(0.), px(0.)));
                    window.focus(&field, cx);
                    cx.notify();
                } else if self.finds(cx) && !self.full_open {
                    let field = self.find.read(cx).focus_handle();
                    self.scroll.set_offset(gpui::point(px(0.), px(0.)));
                    window.focus(&field, cx);
                    cx.notify();
                }
            }
            Shortcut::Lyrics => self.toggle_panel(Panel::Lyrics, cx),
            Shortcut::UpNext => self.toggle_panel(Panel::UpNext, cx),
            Shortcut::MiniPlayer => {
                let anchor = window.bounds();
                self.session
                    .update(cx, |session, cx| session.open_mini(Some(anchor), cx));
            }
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
                } else if self.library_return.is_some() || !self.state.read(cx).history.is_empty() {
                    self.back(cx);
                }
            }
        }
    }

    fn library_visit(state: &ShellState) -> crate::library_return::Visit<'_, (uuid::Uuid, u64)> {
        // Keep the original confirmed identity while away from Library. A busy/failed/expired
        // profile is no identity at all, and a renewed epoch cannot inherit the old bookmark.
        let owner = state
            .inbox_profile()
            .zip(state.accounts.as_ref().map(|a| a.epoch))
            .filter(|_| state.signed_in());
        crate::library_return::Visit {
            owner,
            route: &state.route,
            requested: state.loading().or(state.failed()),
            history: &state.history,
        }
    }

    pub(crate) fn library_scope(
        state: &ShellState,
    ) -> Option<(goosic_gpui::state::Section, uuid::Uuid)> {
        let Place::Library(section) = Place::parse(&state.route)? else {
            return None;
        };
        if state.loading().is_some() || state.failed().is_some() || !state.signed_in() {
            return None;
        }
        Some((section, state.inbox_profile()?))
    }

    fn can_find_library(&self, cx: &gpui::App) -> bool {
        self.library_find_scope.is_some()
            && self.library_find_scope == Self::library_scope(self.state.read(cx))
    }

    /// Only some of the Library section on screen is shown.
    fn filters_library(&self, cx: &gpui::App) -> bool {
        self.can_find_library(cx) && !self.library_find.read(cx).text().trim().is_empty()
    }

    /// The Library section on screen is by title, which takes all of it.
    fn sorts_library(&self, cx: &gpui::App) -> bool {
        self.can_find_library(cx) && crate::preferences::Preferences::get(cx).library_by_title
    }

    fn sort_library(&mut self, by_title: bool, cx: &mut Context<Self>) {
        if self.library_order.set_by_title(by_title) {
            self.sight.invalidate_measurements();
            if self.can_find_library(cx) {
                self.scroll.set_offset(gpui::point(px(0.), px(0.)));
            }
            cx.notify();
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
        // Both overlays own the keyboard; unhandled text still needs the platform input method.
        if self.dialog.is_some() || self.quick.is_some() {
            return;
        }
        let key = &event.keystroke;
        if key.key == "escape" && !key.modifiers.modified() {
            if self.full_open {
                self.leave_full(window, cx);
            } else if self.expanded && !self.docked {
                self.expanded = false;
                cx.notify();
            } else if self.backgrounds.read(cx).adjusting() {
                self.backgrounds
                    .update(cx, |backgrounds, cx| backgrounds.adjust(false, cx));
            } else {
                return;
            }
            return cx.stop_propagation();
        }
        let queue = if self.full_open {
            self.full.read(cx).open_queue()
        } else {
            (self.panel == Some(Panel::UpNext)).then(|| self.queue.clone())
        };
        let field = self.find.read(cx).focus_handle().is_focused(window)
            || self.library_find.read(cx).focus_handle().is_focused(window)
            || self.search.read(cx).is_typing(window, cx)
            || queue
                .as_ref()
                .is_some_and(|queue| queue.read(cx).typing(window, cx));
        let bare = self.focus.is_focused(window)
            || self.full.read(cx).is_focused(window)
            || song_has_focus(window);
        let pressed = shortcut(key, system::mac(), field, !bare && !field);
        if let Some(pressed) = pressed {
            self.press(pressed, window, cx);
            return cx.stop_propagation();
        }
        if let Some(queue) = queue.filter(|_| !field) {
            if queue.update(cx, |queue, cx| queue.typed(key, window, cx)) {
                cx.stop_propagation();
            }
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

    /// The colour of a page drawn over its own picture's colours, if this is one.
    /// The colour of the photo behind the page, while there is one.
    fn photo_tint(&self, cx: &gpui::App) -> Option<gpui::Hsla> {
        let backgrounds = self.backgrounds.read(cx);
        let shown = backgrounds.shows(&self.at(cx), cx.global::<Theme>(), cx);
        shown.then(|| backgrounds.tint(cx)).flatten()
    }

    /// The theme of what stands beside the page and lets it through. It is glass, which softens what is
    /// behind the words enough by itself.
    fn beside_page(&self, theme: &Theme, cx: &gpui::App) -> Theme {
        let mut theme = match self.art_tint(cx) {
            Some(tint) => page_theme(theme, tint),
            None => self.browsing(theme, cx),
        };
        theme.words_shade = None;
        theme
    }

    /// The theme of a page that has no colours of its own: over the listener's photo, over the
    /// colours of the song that is playing, or over neither.
    fn browsing(&self, theme: &Theme, cx: &gpui::App) -> Theme {
        if let Some(tint) = self.photo_tint(cx) {
            return photo_theme(theme, tint, self.backgrounds.read(cx).shade(cx));
        }
        let tint = theme.colors.background.opacity(backdrop::tint(theme.dark));
        match self.backdrop.hardest(tint, theme.dark) {
            Some(behind) => over_colours(theme, behind),
            None => theme.clone(),
        }
    }

    /// The theme of what floats over the page on glass of its own. The glass shows the page's colour, so
    /// its words are as light or dark as the page's.
    fn over_page(&self, theme: &Theme, cx: &gpui::App) -> Theme {
        let art = self.art_tint(cx).map(|tint| page_theme(theme, tint));
        let photo = || self.photo_tint(cx).map(|_| self.browsing(theme, cx));
        let page = art.or_else(photo);
        over_glass(theme, page)
    }

    /// The theme of what floats over the whole window: over the page, or over the full player, which is
    /// always dark.
    fn floats_on(&self, theme: &Theme, cx: &gpui::App) -> Theme {
        if self.full_open {
            over_glass(&theme.with_appearance(true), None)
        } else {
            self.over_page(theme, cx)
        }
    }

    /// Goes to a page the background is behind, and opens the bar that adjusts it.
    fn adjust_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.full_open {
            self.leave_full(window, cx);
        }
        if !crate::backgrounds::browsing_route(&self.at(cx)) {
            self.go(Destination::Page(Route::Home), window, cx);
        }
        self.backgrounds
            .update(cx, |view, cx| view.adjust(true, cx));
    }

    /// What letting go of a song, an album, an artist or a playlist on the sidebar does.
    fn land(&mut self, carried: Carried, landing: Landing, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let said = match landing {
            Landing::ListenLater => match carried.later {
                Some(item) if !state.later().has(&item.key()) => {
                    return self.ask(cx, |state| state.toggle_later(item));
                }
                Some(_) => "That’s already in Listen Later.",
                None if carried.pinned => return,
                None => "Listen Later keeps songs, albums and playlists.",
            },
            Landing::Pins(_) if carried.entity.is_none() => return,
            Landing::Pins(at) => {
                let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
                let owner = state.sidebar_pin_scope();
                match carried
                    .pin
                    .filter(|(scope, _)| Some(scope) == owner.as_ref())
                {
                    None if owner.is_none() => "Sign in to pin things to the sidebar.",
                    None => "That can’t be pinned to the sidebar.",
                    Some((owner, pin)) => {
                        let there = pins.contains_key(owner.profile, &pin.key);
                        let foreign = matches!(&pin.key, PinKey::Playlist(id)
                            if !crate::sidebar::own(state, id));
                        if there && at.is_none() && !carried.pinned {
                            "That’s already pinned."
                        } else if !there && foreign {
                            "Only your own playlists can be pinned."
                        } else if !there && pins.list(owner.profile).len() >= LIMIT {
                            "The sidebar is full. Drag a pin out to make room."
                        } else {
                            let edit = PinEdit::Place(pin, at);
                            return edit_pins(&self.state, &owner, &edit, cx);
                        }
                    }
                }
            }
        };
        self.ask(cx, |state| state.say(said));
    }

    /// Where the sidebar ends and the page can be reached.
    fn sidebar_edge(&self) -> Pixels {
        match self.placement.form {
            Form::Rail => self.placement.reserved,
            _ => Size::SIDEBAR_WIDTH + Size::SIDEBAR_INSET,
        }
    }

    /// Follows a pin dragged out of the sidebar, and unpins it when it is let go.
    fn pin_leaves(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // A drag given up with Escape has nothing to say here any more.
        if !cx.has_active_drag() {
            self.unpinning = None;
        }
        let edge = self.sidebar_edge();
        let shell = cx.entity().downgrade();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_drag_move(
                cx.listener(move |shell, drag: &gpui::DragMoveEvent<Carried>, _, cx| {
                    let away = drag.event.position.x > edge;
                    let carried = drag.drag(cx);
                    let leaving = carried.pin.as_ref().filter(|_| carried.pinned && away).map(
                        |(owner, pin)| (owner.clone(), pin.key.clone(), carried.title.clone()),
                    );
                    if leaving != shell.unpinning {
                        shell.unpinning = leaving;
                        cx.notify();
                    }
                }),
            )
            .when(self.unpinning.is_some(), |over| {
                over.child(gpui::canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                            if phase != gpui::DispatchPhase::Capture || !cx.has_active_drag() {
                                return;
                            }
                            let _ = shell.update(cx, |shell, cx| {
                                if let Some((owner, key, title)) = shell.unpinning.take() {
                                    edit_pins(&shell.state, &owner, &PinEdit::Remove(key), cx);
                                    let said = format!("{title} is no longer pinned.");
                                    shell.ask(cx, |state| state.say(said));
                                }
                            });
                        });
                    },
                ))
            })
    }

    /// Lets a picture be dropped anywhere on the window. GPUI's own `on_drop` asks whether the
    /// pointer is over the element, which it denies after a key was the last thing pressed, and a
    /// file dragged in from another app does not change that. So the drag is followed here.
    fn picture_drop(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let shell = cx.entity().downgrade();
        let dropping = self.dropping.is_some();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_drag_move(cx.listener(
                |shell, drag: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                    if shell.dialog.is_none() && shell.dropping.is_none() {
                        shell.dropping = drag.drag(cx).paths().first().cloned();
                        cx.notify();
                    }
                },
            ))
            .on_file_drop_exit(cx.listener(|shell, _, _, cx| {
                shell.dropping = None;
                cx.notify();
            }))
            .when(dropping, |over| {
                over.flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(Space::M)
                    .bg(gpui::black().opacity(0.6))
                    .text_color(gpui::white())
                    .child(
                        goosic_gpui_kit::icon(Icon::Picture)
                            .size(px(40.))
                            .text_color(gpui::white()),
                    )
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Drop to use as your background"),
                    )
                    .child(gpui::canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            window.on_mouse_event(
                                move |_: &gpui::MouseUpEvent, phase, window, cx| {
                                    if phase != gpui::DispatchPhase::Capture {
                                        return;
                                    }
                                    let _ = shell.update(cx, |shell, cx| {
                                        if let Some(path) = shell.dropping.take() {
                                            shell.adjust_background(window, cx);
                                            shell
                                                .backgrounds
                                                .update(cx, |view, cx| view.take(path, cx));
                                            cx.notify();
                                        }
                                    });
                                },
                            );
                        },
                    ))
            })
    }

    fn art_tint(&self, cx: &gpui::App) -> Option<gpui::Hsla> {
        let Some(Place::Entity { entity, .. }) = Place::parse(&self.at(cx)) else {
            return None;
        };
        let state = self.state.read(cx);
        if state.failed().is_some() {
            return None;
        }
        let page = state.page.as_ref();
        let loading = state.loading().is_some();
        let base = match entity {
            EntityReference::Album(_) | EntityReference::Playlist(_) => {
                let has_cover = page.is_some_and(|page| page.cover().is_some());
                (loading || has_cover && !self.art.failed()).then(page_art::default_tint)
            }
            EntityReference::Artist(_) => {
                let has_header = page.is_some_and(|page| page.artist.is_some());
                (loading || has_header).then(artist_hero::default_tint)
            }
            EntityReference::Category(_) => None,
        };
        base.map(|base| self.art.tint(base))
    }

    /// The glass of the docked sidebar and of the side panel beside the page. It is drawn with the
    /// page, and what stands on it by its own layer, so that both always show the same colours.
    fn columns(
        &self,
        art: Option<(page_art::Stand, gpui::Hsla)>,
        theme: &Theme,
    ) -> Vec<AnyElement> {
        let Placement {
            docked,
            width,
            panel,
            ..
        } = self.placement;
        let sidebar = Size::SIDEBAR_WIDTH * (docked - 1.);
        [
            (docked > 0., Glass::Sidebar, sidebar, Size::SIDEBAR_WIDTH),
            (
                panel > px(0.),
                Glass::SidePanel,
                width - panel,
                Size::SIDE_PANEL,
            ),
        ]
        .into_iter()
        .filter(|(shown, ..)| *shown)
        .map(|(_, glass, left, wide)| {
            // A sheet that floats shows the page's colours through itself and round it.
            let colours = art
                .filter(|_| !theme.columns_float())
                .map(|(stand, tint)| page_art::over_glass(&self.art, stand, left, tint, theme));
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(left)
                .w(wide)
                .child(glass_surface(glass, theme))
                .children(colours)
                .into_any_element()
        })
        .collect()
    }

    /// The page, with what floats over its top.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        // Over a photo, as over a cover's colours, the page is drawn light on dark.
        let photo_tint = self.photo_tint(cx);
        let theme = self.browsing(&theme, cx);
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
        // The name keeps clear of the rail, and as far from the other side, so it stays centred.
        let hero_side = HERO_SIDE.max(reserved - hero_left + Space::M);

        let shell = cx.entity().downgrade();
        let choose = Self::chooser(cx);

        let header = {
            let state = self.state.read(cx);
            state.page.as_ref().and_then(|page| page.artist.clone())
        };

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
            settings::page(
                &self.state,
                insets,
                &choose,
                &theme,
                settings::SidebarViewport {
                    scroll: self.scroll.clone(),
                    player_clearance: goosic_gpui_kit::scroll::player_bottom_inset(
                        self.placement.available(),
                    ),
                },
                window,
                cx,
            )
        } else {
            Vec::new()
        };
        let (artwork, scope, request) = {
            let state = self.state.read(cx);
            let wanted = state
                .settings
                .as_ref()
                .is_none_or(|settings| settings.artwork_background);
            let player = self.player.read(cx);
            let artwork = player
                .song
                .as_ref()
                .filter(|_| wanted)
                .and_then(|song| song.thumbnail.clone());
            (
                artwork,
                crate::artwork::visual_scope(state),
                player.artwork_request(),
            )
        };
        let custom_browsing = photo_tint.is_some();
        // The photo is already a static RenderImage. Do not
        // request a cover to hide behind it or schedule any extra animation.
        self.backdrop.show_browsing(
            scope.clone(),
            crate::artwork_attempt::Request::Track(request),
            artwork.as_deref(),
            custom_browsing,
            window,
            cx,
        );
        // An album, a playlist and an artist are drawn over their own picture's colours, from the
        // moment they are asked for. A collection with no cover, or whose cover never comes, is an
        // ordinary page.
        let hero_height = px(hero::height(f32::from(hero_width).into()) as f32);
        // Pulled past its top, the page takes what is behind it along.
        let scrolled = -(self.scroll.offset().y + self.scroll.stretch().y.max(px(0.)));
        let asked = match Place::parse(&key) {
            Some(Place::Entity { entity, .. }) => Some(entity),
            _ => None,
        };
        let state = self.state.read(cx);
        let (loading, failed) = (state.loading().is_some(), state.failed().is_some());
        let settled = !loading && !failed;
        match asked {
            Some(EntityReference::Album(_) | EntityReference::Playlist(_)) => {
                let cover = state.page.as_ref().filter(|_| settled);
                let cover = cover.and_then(|page| page.cover()).map(str::to_owned);
                let allowed = self.art.context(
                    scope.clone(),
                    crate::artwork_attempt::Request::Page(key.clone()),
                    window,
                    cx,
                );
                let art = cover.as_deref().filter(|_| allowed);
                self.art
                    .show(art, Cut::Page, |shell| &mut shell.art, window, cx);
            }
            Some(EntityReference::Artist(_)) => {
                let header = header.as_ref().filter(|_| settled);
                let art = header.and_then(artist_hero::picture);
                let (url, cut) = art.map_or((None, self.art.cut()), |(url, cut)| (Some(url), cut));
                let allowed = self.art.context(
                    scope,
                    crate::artwork_attempt::Request::Page(key.clone()),
                    window,
                    cx,
                );
                self.art.show(
                    url.filter(|_| allowed),
                    cut,
                    |shell| &mut shell.art,
                    window,
                    cx,
                );
            }
            _ => self.art.rest(window, cx),
        }
        let state = self.state.read(cx);
        let place = Place::parse(&key);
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
        let art_tint = self.art_tint(cx);
        // The page comes to its colour by itself, and what stands on the page has layers of its own.
        let light_words = art_tint.map(|tint| page_theme(&theme, tint).dark);
        if light_words != self.light_words {
            self.light_words = light_words;
            let beside = [self.sidebar_layer.clone(), self.bar_layer.clone()];
            cx.defer(move |cx| {
                beside
                    .iter()
                    .for_each(|layer| layer.update(cx, |_, cx| cx.notify()))
            });
        }
        let is_artist = art_tint.is_some() && matches!(asked, Some(EntityReference::Artist(_)));
        let (mut art_theme, mut art_layer, mut art_veil, mut art_stand) = (None, None, None, None);
        if let Some(tint) = art_tint {
            let theme = page_theme(&theme, tint);
            let behind = Behind {
                scrolled,
                tint,
                theme: &theme,
            };
            let art = &mut self.art;
            let (backing, stand) = if is_artist {
                let room = Room {
                    left: hero_left,
                    width: hero_width,
                };
                let name = HeroName::fit(&title, hero_width - hero_side * 2., hero_height, window);
                page_art::artist(art, room, hero_height, name.height(), &behind, window, cx)
            } else {
                page_art::collection(art, insets, width, &behind, window, cx)
            };
            (art_layer, art_veil) = (Some(backing.layer), backing.veil);
            art_stand = Some((stand, tint));
            art_theme = Some(theme);
        }
        let over_art = art_layer.is_some();

        let about_out = still_out("about-out", self.about_open, window, cx);
        let state = self.state.read(cx);
        // As on the Mac: a page the sidebar leads to has no Back; one opened from another does.
        let own = place.as_ref().is_some_and(Place::is_liked_music);
        let can_go_back = matches!(place, Some(Place::Entity { .. }))
            && !own
            && (!state.history.is_empty() || !settled && !state.route.is_empty());
        let on_search = matches!(
            &place,
            Some(Place::Search { .. } | Place::Route(Route::Search))
        );
        let on_home = place == Some(Place::Route(Route::Home));
        // Beside the music it is made from, for whoever has some.
        let shares_taste = (place == Some(Place::History))
            .then(|| crate::dialog::taste_card::scope(state))
            .flatten()
            .filter(|_| state.signed_in() && state.page.as_ref().is_some_and(|p| !p.is_empty()));
        let plays_later = place == Some(Place::ListenLater)
            && self
                .state
                .read(cx)
                .later()
                .items()
                .iter()
                .any(|item| matches!(item, goosic_shell_support::listen_later::Item::Song(_)));
        let on_landing = place == Some(Place::Route(Route::Search));
        let on_settings = place == Some(Place::Route(Route::Settings));
        // What only an account has, with no account to ask or one whose session has ended.
        let wants_account = place.as_ref().is_some_and(Place::needs_account)
            && (!state.account_metadata_available() || !state.signed_in() || state.session_expired);
        let is_collection = matches!(
            &place,
            Some(Place::Entity {
                entity: EntityReference::Album(_) | EntityReference::Playlist(_),
                ..
            })
        );
        let page_theme = art_theme.unwrap_or_else(|| theme.clone());
        let columns = self.columns(art_stand, &page_theme);

        self.sight.show(&key, window.viewport_size().height);
        let (tracks, rows) = state.listed_view();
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
        let library_scope = self
            .library_find_scope
            .filter(|_| self.can_find_library(cx));
        let verified_scope = library_scope
            .and_then(|(section, _)| state.sidebar_pin_scope().map(|owner| (section, owner)));
        let retain_order = verified_scope.is_some();
        if self.library_matches.context(verified_scope) {
            self.library_order.clear();
        }
        let library_tools = library_scope.map(|_| {
            let shelf = state.page.as_ref().and_then(|page| page.shelves.first());
            let cards = shelf.map_or(&[][..], |shelf| shelf.cards.as_slice());
            let query = self.library_find.read(cx).text();
            let sorted =
                self.library_order
                    .scoped_positions(cards, |c| c.title.as_str(), retain_order);
            let positions = self
                .library_matches
                .positions(shelf, query.trim(), sorted.as_ref());
            page::LibraryTools {
                field: &self.library_find,
                query,
                sorting: state.next_cursor.is_some() && !state.more_failed(),
                sorted,
                positions,
            }
        });
        let showing = place
            .as_ref()
            .zip(state.page.as_ref())
            .map(|(place, page)| Showing {
                place,
                page,
                tracks: &tracks,
                rows: rows.as_deref(),
                row_entries: state.row_entries(),
                row_revision: state.row_revision(),
                route: &state.route,
                sight: &self.sight,
                taste: crate::dialog::taste_card::scope(state)
                    .filter(|_| state.signed_in() && place.is_liked_music() && !page.is_empty()),
                kept,
                busy,
                later: state.later(),
                find,
                library_tools,
                pin_context: if settled {
                    crate::menus::PinContext::capture(state)
                } else {
                    None
                },
                count: state.listed_song_count(&tracks),
                has_more: page.truncated || state.next_cursor.is_some(),
                current,
                queued: state.page_is_queued() && player.can_toggle(),
                insets,
                width,
                scale: window.scale_factor(),
                art: over_art.then_some(&self.art).filter(|_| !is_artist),
            });
        // A biography is useful even when there are no top songs or shelves. During navigation
        // keep the placeholder rather than borrowing facts or actions from the previous artist.
        let artist_header = is_artist.then(|| {
            let details = showing.as_ref().filter(|_| settled);
            page::artist(
                &title,
                details,
                (hero_width, hero_side),
                hero_height,
                &choose,
                &page_theme,
            )
        });
        let artist_more = if settled
            && matches!(
                &place,
                Some(Place::Entity {
                    entity: EntityReference::Artist(_),
                    ..
                })
            ) {
            crate::menus::ArtistPageTarget::capture(state)
        } else {
            None
        };
        let showing = showing.filter(|showing| {
            settled && !wants_account && page::show_empty_or_populated(showing.place, showing.page)
        });

        let query = match &place {
            Some(Place::Search { query, .. }) => query.clone(),
            _ => String::new(),
        };
        let subtitle = theme.text(TextRole::PageSubtitle);
        let mut wants_more = false;
        let mut sections = Vec::new();
        if let Some(header) = artist_header {
            sections.push(
                div()
                    .pl(hero_left)
                    .pr(panel)
                    .child(header)
                    .into_any_element(),
            );
        }
        sections.extend(match &showing {
            _ if on_landing => landing,
            _ if on_settings => settings_page,
            _ if wants_account && !loading => {
                let ended = state.session_expired;
                let unavailable = !state.account_metadata_available();
                let (title, detail, label) = if unavailable {
                    (
                        if state.accounts_failed { "Accounts unavailable" } else { "Checking accounts…" },
                        "Try reading your account status again. If the problem continues, restart Goosic.",
                        "Retry",
                    )
                } else if ended {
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
                        if unavailable {
                            state.retry_accounts();
                            return;
                        }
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
                            .disabled(state.account_busy() || (unavailable && state.accounts_refreshing()))
                            .on_click(sign_in)
                            .into_any_element(),
                    ),
                    insets,
                    &page_theme,
                )]
            }
            _ if loading => page::loading(
                place.as_ref(),
                insets,
                width,
                &choose,
            ),
            Some(showing) => {
                let left = self.scroll.max_offset().y + self.scroll.offset().y;
                // By title, the first of them can be on the last page.
                wants_more = (self.sorts_library(cx)
                    || (!self.filters_library(cx) && left < LOAD_AHEAD))
                    && state.next_cursor.is_some()
                    && !state.loading_more()
                    && !state.refreshing()
                    && !state.more_failed();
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
        if self.filters_library(cx)
            && !self.sorts_library(cx)
            && state.next_cursor.is_some()
            && !state.more_failed()
        {
            let busy = state.loading_more() || state.refreshing();
            let expected = self.library_find_scope;
            let cursor = state.next_cursor.clone();
            sections.push(
                div()
                    .pl(insets.left)
                    .child(
                        Button::new(
                            "library-find-more",
                            if busy {
                                "Loading more…"
                            } else {
                                "Load more items"
                            },
                        )
                        .disabled(busy)
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            let state = shell.state.read(cx);
                            if shell.library_find_scope == expected
                                && shell.filters_library(cx)
                                && !state.loading_more()
                                && !state.refreshing()
                                && state.next_cursor == cursor
                            {
                                shell.load_more(cx);
                            }
                        })),
                    )
                    .into_any_element(),
            );
        }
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
        let about = about_out
            .then(|| state.page.as_ref().filter(|page| page.artist.is_some()))
            .flatten()
            .map(|page| {
                // Under the whole row, 30 above the hero's foot, or it would cover Play, which is
                // larger than About. About is the first of three.
                let button = hero_left + hero_width / 2. - px(85.);
                let foot = hero_height - scrolled - px(30. - 8.);
                let shell = shell.clone();
                // Its glass shows the artist's page, whatever the window's appearance is.
                let over = self.over_page(cx.global::<Theme>(), cx);
                let popover = Popover::new("about-popover", format!("About {title}"))
                    .anchor(gpui::point(button - px(222.), foot))
                    // About's own circle, above the popover.
                    .opens_from({
                        let circle = px(46.);
                        // In the middle of the row, which is 72 high.
                        let middle = gpui::point(button, foot - px(8.) - px(36.));
                        let size = gpui::size(circle, circle);
                        (gpui::Bounds::centered_at(middle, size), circle / 2.)
                    })
                    .leaving(!self.about_open)
                    .child(page::about(
                        page,
                        // Down to the window's edge, so it stays under its button.
                        (window.viewport_size().height - foot - px(40.)).clamp(px(160.), px(440.)),
                        &over,
                    ))
                    .on_dismiss(move |window, cx| {
                        let _ = shell.update(cx, |shell, cx| {
                            shell.about_open = false;
                            window.focus(&shell.focus, cx);
                            cx.notify();
                        });
                    });
                themed(over, popover)
            });
        if wants_more {
            cx.defer_in(window, |shell, _, cx| {
                let state = shell.state.read(cx);
                if (shell.sorts_library(cx) || !shell.filters_library(cx))
                    && !state.loading_more()
                    && state.loading().is_none()
                {
                    shell.load_more(cx);
                }
            });
        }

        let top = if is_artist {
            px(0.)
        } else if on_search {
            search::header()
        } else {
            Size::TITLE_BAR + Space::XL
        };
        let mut scroller = ScrollView::new("page", title.clone())
            .track(self.scroll.clone())
            .content_insets(
                top,
                goosic_gpui_kit::scroll::player_bottom_inset(self.placement.available()),
            );
        // The song's artwork behind the page has no one colour the edge could fade to, so what
        // scrolls under the title bar goes behind the artwork, drawn again there.
        let art_behind = (!over_art)
            .then(|| {
                let tint = theme.colors.background.opacity(backdrop::tint(theme.dark));
                if custom_browsing {
                    self.backgrounds.read(cx).layer(cx)
                } else {
                    self.backdrop.layer(tint)
                }
            })
            .flatten();
        let veil = if over_art {
            art_veil
        } else if custom_browsing {
            let size = window.viewport_size();
            self.backgrounds.read(cx).veil(scrolled, size, cx)
        } else {
            let page = theme.colors.background;
            let tint = page.opacity(backdrop::tint(theme.dark));
            self.backdrop
                .veil(scrolled, window.viewport_size(), page, tint)
        };
        scroller = if over_art || art_behind.is_some() {
            scroller.fade_edges(false)
        } else {
            scroller.under_title_bar()
        };
        let names_itself =
            names_itself(is_artist, is_collection, failed, wants_account, on_landing);
        // What a page keeps, such as how far each shelf has scrolled and whether it has arrived,
        // is that page's own. The library's lists are one page with a picker, which has to outlive
        // the switch to slide its lift and keep the keyboard.
        let body_id: SharedString = match &place {
            Some(Place::Library(_)) => "page-library".into(),
            _ => format!("page-{key}").into(),
        };
        let page = focus_region(div().id("page-region"), 1)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .text_color(page_theme.colors.text_primary)
            .children(art_behind)
            .children(art_layer)
            .child(themed(
                page_theme.clone(),
                div().size_full().child(
                    scroller.child(
                        div()
                            .id(body_id)
                            .flex()
                            .flex_col()
                            .gap(Space::SHELF_GAP)
                            .when(!names_itself && !title.is_empty(), |page| {
                                page.child(
                                    div()
                                        .pl(insets.left)
                                        .pr(insets.right)
                                        .when(
                                            on_home || plays_later || shares_taste.is_some(),
                                            |heading| {
                                                heading.flex().items_center().justify_between()
                                            },
                                        )
                                        .child(Heading::new("page-title", title.clone(), 1))
                                        .when(on_home, |heading| {
                                            heading.child(
                                                Button::new("home-background", "Background")
                                                    .icon(Icon::Picture)
                                                    .style(ButtonStyle::Glass)
                                                    .on_click(cx.listener(
                                                        |shell, _, window, cx| {
                                                            shell.adjust_background(window, cx)
                                                        },
                                                    )),
                                            )
                                        })
                                        .when_some(shares_taste, |heading, owner| {
                                            heading.child(page::share_taste(owner, &choose))
                                        })
                                        .when(plays_later, |heading| {
                                            heading.child(
                                                Button::new("play-later", "Play all")
                                                    .icon(Icon::Play)
                                                    .style(ButtonStyle::Glass)
                                                    .on_click(cx.listener(
                                                        |shell, _, window, cx| {
                                                            shell.choose(
                                                                Choice::PlayPage,
                                                                window,
                                                                cx,
                                                            )
                                                        },
                                                    )),
                                            )
                                        })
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
            ))
            .children(veil);

        let available = self.placement.available();
        let adjusting = self.backgrounds.read(cx).adjusting().then(|| {
            let above = Size::player_height(available) + Size::PLAYER_BOTTOM_CLEARANCE + Space::M;
            let bar =
                crate::background_bar::bar(&self.state, &self.backgrounds, available, &theme, cx);
            div()
                .absolute()
                .bottom(above)
                .left(reserved + Size::PLAYER_SIDE_CLEARANCE)
                .w(available)
                .flex()
                .justify_center()
                .child(themed(theme.clone(), bar))
        });

        // Back stands after the button that expands the rail.
        let beside_menu =
            (sidebar::rail_button(window) + Size::MIN_HIT_TARGET + Space::S) * (1. - docked);
        let title_bar = frame::drag_band("title-band", window, cx)
            .when(can_go_back, |bar| {
                bar.child(
                    div()
                        .absolute()
                        .top((Size::TITLE_BAR - Size::CONTROL_HEIGHT) / 2.)
                        .left(insets.left.max(beside_menu))
                        .child(frame::on_band(themed(
                            page_theme.clone(),
                            IconButton::new("back", Icon::Back, "Back")
                                .style(ButtonStyle::Glass)
                                .on_click(cx.listener(|shell, _, _, cx| shell.back(cx))),
                        ))),
                )
            })
            .when_some(artist_more, |bar, target| {
                let origin = Origin::default();
                bar.child(
                    div()
                        .debug_selector(|| "artist-toolbar-more".into())
                        .absolute()
                        .top((Size::TITLE_BAR - Size::CONTROL_HEIGHT) / 2.)
                        // On Windows the caption is ours; keep entirely outside it and the side pane.
                        .right(panel.max(frame::caption_width(window)) + Space::L)
                        .child(frame::on_band(themed(
                            page_theme,
                            IconButton::new("artist-more", Icon::More, "More artist options")
                                .style(ButtonStyle::Glass)
                                .origin(&origin)
                                .on_click(cx.listener(
                                    move |shell, event: &gpui::ClickEvent, window, cx| {
                                        shell.choose(
                                            Choice::Menu(
                                                crate::menus::Kind::ArtistPage(target.clone()),
                                                origin.spot(event.position()),
                                                false,
                                            ),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                        ))),
                )
            });

        let over_page = self.over_page(cx.global::<Theme>(), cx);
        div()
            .size_full()
            .child(page)
            .children(columns)
            .child(title_bar)
            .when(on_search, |root| {
                root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(reserved)
                        .w(self.placement.visible())
                        // Its glass floats over the page, as the player's does.
                        .child(themed(over_page, self.search.clone())),
                )
            })
            .children(about)
            .children(adjusting)
            .into_any_element()
    }

    /// The queues that others replaced, waiting in a circle at the player's left. Also how much
    /// of the player's room it takes.
    fn way_back(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<ReturnMenu>, Pixels) {
        let available = self.placement.available();
        let beside = way_back_stands_beside(available);
        // Where it would stand over the player, the background's own bar has the place.
        let hidden = !beside && self.backgrounds.read(cx).adjusting();
        let waiting = match hidden {
            true => Vec::new(),
            false => self.state.read(cx).ways_back(),
        };
        let waits = !waiting.is_empty();
        if waits {
            self.ways_back_last = waiting;
        } else if *self.way_back_open.read(cx) {
            // The next one that waits comes closed.
            self.way_back_open.update(cx, |open, _| *open = false);
        }
        let opened = *self.way_back_open.read(cx);
        let up = |on: bool| if on { 1. } else { 0. };
        let open = follow("way-back-opens", up(opened), Motion::Morph, window, cx);
        let settled = follow(
            "way-back-settles",
            up(opened),
            Motion::MorphSettle,
            window,
            cx,
        );
        // Left open, it is a circle again before it goes.
        let shown = up(waits || open > 0.15);
        let shown = follow("way-back-comes", shown, Motion::Drop, window, cx);
        if shown <= 0. && !waits {
            self.ways_back_last.clear();
        }
        let room = if beside {
            (ReturnMenu::CIRCLE + ReturnMenu::GAP) * shown.clamp(0., 1.)
        } else {
            px(0.)
        };
        let scale = window.scale_factor();
        let ways = self.ways_back_last.iter().map(|way| WayTo {
            title: way.title.clone().into(),
            detail: way.detail.clone().into(),
            art: crate::page::track_cover_source(
                way.thumbnail.as_deref(),
                false,
                Size::ROW_ARTWORK,
                scale,
            ),
        });
        let ways: Vec<_> = ways.collect();
        let menu = (!ways.is_empty()).then(|| {
            let opens = self.way_back_open.clone();
            ReturnMenu::new(
                "way-back",
                ways,
                move |open, _, cx| {
                    opens.update(cx, |now, cx| {
                        *now = open;
                        cx.notify();
                    })
                },
                cx.processor(|shell, place, _, cx| {
                    shell.way_back_open.update(cx, |open, _| *open = false);
                    shell
                        .player
                        .update(cx, |player, cx| player.go_back_to_queue(place, cx));
                    cx.notify();
                }),
                cx.listener(|shell, _, _, cx| {
                    shell.way_back_open.update(cx, |open, _| *open = false);
                    shell.state.update(cx, |state, cx| {
                        state.clear_ways_back();
                        cx.notify();
                    });
                }),
            )
            .at(shown, open, settled)
            .opened(opened)
            .within(available)
            .clears(if beside {
                Size::PLAYER_HEIGHT + ReturnMenu::GAP
            } else {
                px(0.)
            })
            .comes_from(if beside {
                gpui::point(ReturnMenu::CIRCLE + ReturnMenu::GAP, px(0.))
            } else {
                gpui::point(px(0.), ReturnMenu::CIRCLE + Space::M)
            })
        });
        (menu, room)
    }

    /// The player, over the page, and the way back beside it.
    fn player_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let available = self.placement.available();
        let (way_back, room) = self.way_back(window, cx);
        let join = GlassJoin::default();
        let over_page = self.over_page(cx.global::<Theme>(), cx);
        // The player stays in the middle for as long as the circle has room there, then gives way.
        let player = (available - room).min(Size::PLAYER_MAX_WIDTH);
        let left = ((available - player) / 2.).max(room);
        let beside = way_back_stands_beside(available);
        let circle = if beside {
            left - ReturnMenu::CIRCLE - ReturnMenu::GAP
        } else {
            left
        };
        focus_region(div().id("player-region"), 2)
            .absolute()
            .bottom(Size::PLAYER_BOTTOM_CLEARANCE)
            .left(self.placement.reserved + Size::PLAYER_SIDE_CLEARANCE)
            .w(available)
            .child(
                div()
                    .debug_selector(|| "player-place".into())
                    .ml(left)
                    .w(player)
                    .child(themed(
                        over_page.clone(),
                        PlayerBar {
                            player: self.player.clone(),
                            state: self.state.clone(),
                            available,
                            volume_open: self.volume_open.clone(),
                            panel: self.panel,
                            choose: Self::chooser(cx),
                            join: join.clone(),
                        },
                    )),
            )
            // After the player, whose glass it is a drop of.
            .children(way_back.map(|menu| {
                let menu = menu.joined(&join);
                div()
                    .absolute()
                    .left(circle)
                    .bottom(if beside {
                        px(0.)
                    } else {
                        Size::player_height(available) + Space::M
                    })
                    .child(themed(over_page, menu))
            }))
            .into_any_element()
    }

    /// The sidebar, over the page and, while it floats, over the player.
    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Placement {
            form,
            docked,
            floated,
            gathered,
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
        let on_land = {
            let shell = shell.clone();
            Rc::new(
                move |carried, landing, _: &mut Window, cx: &mut gpui::App| {
                    let _ = shell.update(cx, |shell, cx| shell.land(carried, landing, cx));
                },
            )
        };
        let account_origin = Origin::default();
        let on_account = {
            let (choose, origin) = (choose.clone(), account_origin.clone());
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
                let spot = origin.spot(at);
                choose(Choice::Menu(Kind::Account, spot, true), window, cx)
            })
        };
        let on_menu = Rc::new(move |_: &mut Window, cx: &mut gpui::App| {
            let _ = shell.update(cx, |shell, cx| {
                shell.expanded = !shell.expanded;
                cx.notify();
            });
        });

        // Docked, it stands on the page's colours.
        let theme = cx.global::<Theme>().clone();
        let docked_theme = self.beside_page(&theme, cx);
        let floating_theme = self.over_page(&theme, cx);
        // One piece of glass is the rail or the panel, so each is there until the other has come.
        let forms = [
            (Form::Rail, gathered),
            (Form::Docked, docked),
            (Form::Overlay, floated),
        ];
        let sidebars = forms.map(|(form, shown)| {
            (shown > 0.).then(|| {
                let theme = match form {
                    Form::Docked => docked_theme.clone(),
                    _ => floating_theme.clone(),
                };
                themed(
                    theme,
                    Sidebar {
                        form,
                        shown,
                        rail_place: self.rail_place.clone(),
                        width: Size::SIDEBAR_WIDTH,
                        current: place.clone(),
                        visibility: crate::preferences::Preferences::get(cx).hidden_sidebar_items,
                        who: Who::of(self.state.read(cx), form).with_pins(
                            self.state.read(cx),
                            &crate::preferences::Preferences::get(cx).sidebar_playlist_pins,
                        ),
                        scale: window.scale_factor(),
                        on_open: on_open.clone(),
                        on_land: on_land.clone(),
                        on_menu: on_menu.clone(),
                        on_account: on_account.clone(),
                        account_origin: account_origin.clone(),
                    },
                )
            })
        });

        div()
            .size_full()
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

/// How far the side panel comes from where it floats over the page.
const SIDE_TRAVELS: Pixels = px(48.);

/// Goosic has opened and has yet to ask who is listening.
struct AskWho(bool);

impl gpui::Global for AskWho {}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The Mac's own window buttons give way to those Windows would have.
        #[cfg(target_os = "macos")]
        if self.previews_windows != system::previews_windows() {
            self.previews_windows = !self.previews_windows;
            let shown = if self.previews_windows { 0. } else { 1. };
            crate::mac::fade_window_buttons(window, shown, frame::WINDOW_BUTTONS);
        }
        #[cfg(not(target_os = "macos"))]
        if self.dialog.is_none() && cx.global::<crate::updater::Updates>().has_prompt() {
            cx.defer_in(window, |shell, window, cx| {
                if shell.dialog.is_none() {
                    if let Some(offer) = crate::updater::Updates::take_prompt(cx) {
                        shell.open_dialog(Ask::Update(offer), window, cx);
                    }
                }
            });
        }
        if self.dialog.is_none()
            && (self.who_waits(cx) || crate::announcements::Notices::waiting(cx).is_some())
        {
            cx.defer_in(window, |shell, window, cx| shell.greet(window, cx));
        }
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
        let floated = follow("sidebar-floats", floated, Motion::Gather, window, cx);
        let gathered = up(form == Form::Rail);
        let gathered = follow("sidebar-gathers", gathered, Motion::Gather, window, cx);
        // The overlay floats over the page; only a docked panel or the rail pushes it in, and the
        // page and the player glide with it.
        let rail = Size::SIDEBAR_INSET + Size::SIDEBAR_RAIL;
        let reserved = rail + (Size::SIDEBAR_WIDTH - rail) * docked;
        // Lyrics and Up Next take room beside the page, or float over it in a narrow window.
        self.last_panel = self.panel.unwrap_or(self.last_panel);
        let floats = width < Size::NARROW_BELOW;
        let side_open = up(self.panel.is_some());
        // Beside the page it takes room from it, which must not swing. Over it, it is glass.
        let opens = if floats {
            Motion::Gather
        } else {
            Motion::PanelSwap
        };
        let side_open = follow("side-opens", side_open, opens, window, cx);
        let panel = if floats {
            px(0.)
        } else {
            Size::SIDE_PANEL * side_open.min(1.)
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
            gathered,
            width,
            reserved,
            panel,
        };
        let available = self.placement.available();
        let choose = Self::chooser(cx);
        // What was hidden has not been painted since, so it cannot be replayed as it comes back.
        // A replayed view is also missing from what a screen reader is told, so with one listening
        // nothing is replayed.
        let dialog = self.dialog.as_ref();
        let covered = full_shown >= 1. || dialog.is_some_and(|dialog| dialog.read(cx).covers());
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
        // What stands on the page's colours is drawn for them, as the page is.
        let side_theme = if floats {
            self.over_page(&theme, cx)
        } else {
            self.beside_page(&theme, cx)
        };
        let side = (side_open > 0.).then_some(self.last_panel).map(|panel| {
            let player = Size::player_height(available);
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
                            .right(Size::SIDEBAR_INSET - SIDE_TRAVELS * (1. - side_open))
                            .opacity(side_open.clamp(0., 1.))
                            .bottom(player + Size::PLAYER_BOTTOM_CLEARANCE * 2.)
                            .rounded(Radius::SIDEBAR)
                            .pt(Space::L)
                    } else {
                        side.top_0()
                            .right(Size::SIDE_PANEL * (side_open.min(1.) - 1.))
                            .bottom_0()
                            .pt(Size::TITLE_BAR)
                    }
                })
                .occlude()
                .text_color(side_theme.colors.text_primary)
                // Beside the page, its glass is drawn with the page.
                .when(floats, |side| {
                    side.child(glass_surface(Glass::SidebarOverlay, &side_theme))
                })
                .when(!floats, |side| {
                    side.child(frame::drag_band("queue-band", window, cx))
                })
                .child(
                    div()
                        .relative()
                        .size_full()
                        // Only what is in the panel. A clip is square, and would cut the glass's
                        // shadow into dark corners outside its round ones.
                        .when(floats, |inside| inside.overflow_hidden())
                        .when(!floats, |inside| {
                            let inset = goosic_gpui_kit::column_inset(&side_theme);
                            inside.px(inset).pb(inset)
                        })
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
        let floats = self.menus.read(cx).is_open() || self.dialog.is_some() || self.quick.is_some();
        if floats || self.float_theme.is_none() {
            self.float_theme = Some(self.floats_on(&theme, cx));
        }
        let float_theme = self.float_theme.clone().unwrap_or_else(|| theme.clone());
        let over = |all: Option<AnyElement>| all.map(|all| themed(float_theme.clone(), all));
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
        .font_family(goosic_gpui_kit::ui_font())
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                // Kept as it was, and neither seen nor reached, under the full player or the
                // Christmas greeting.
                .when(covered, |under| under.invisible())
                .child(layer(&self.page_layer))
                .children(side.map(|side| themed(side_theme, side)))
                .child(layer(&self.bar_layer))
                .child(layer(&self.sidebar_layer)),
        )
        .children(full)
        .child(themed(float_theme.clone(), self.menus.clone()))
        .children(
            self.leaving
                .iter()
                .filter_map(|all| over(Some(all.clone().into_any_element()))),
        )
        .children(over(self.quick.clone().map(|all| all.into_any_element())))
        .children(over(self.dialog.clone().map(|all| all.into_any_element())))
        .children(self.notice.clone().filter(|_| noticed > 0.).map(|text| {
            let state = self.state.read(cx);
            let undo: Option<fn(&mut ShellState)> = if state.can_undo_later(&text) {
                Some(ShellState::undo_later)
            } else if state.can_undo_ways_back(&text) {
                Some(ShellState::undo_ways_back)
            } else {
                None
            };
            let toast = Toast::new("notice", text).shown(noticed).down(full_shown);
            let toast = if let Some(undo) = undo {
                let state = self.state.clone();
                toast.action("Undo", move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        undo(state);
                        cx.notify();
                    })
                })
            } else {
                toast
            };
            // The full player and a dialog take the whole window.
            let toast = if covered || full_shown > 0. {
                toast
            } else {
                toast.across(
                    self.placement.reserved + Size::PLAYER_SIDE_CLEARANCE,
                    self.placement.available(),
                )
            };
            themed(self.floats_on(&theme, cx), toast)
        }))
        .child(self.picture_drop(cx))
        .child(self.pin_leaves(cx))
        .children(frame::caption(window, &theme))
        .children(frame::edges(window, &theme, px(0.)))
    }
}

/// Whether something that folds away is still to be drawn.
fn still_out(id: &'static str, open: bool, window: &mut Window, cx: &mut gpui::App) -> bool {
    // Followed while it is open too, or there would be nothing to come back from.
    let out = follow(id, if open { 1. } else { 0. }, Motion::Fold, window, cx);
    open || out > 0.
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
    use crate::christmas::pretend;
    use goosic_protocol::{CatalogItem, CatalogItemKind, CatalogPage, CatalogShelf, ShelfLayout};
    use goosic_shell_support::catalog::{PageView, Track};
    use goosic_shell_support::christmas::Day;
    use gpui::{KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};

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

    fn song(name: &str) -> CatalogItem {
        CatalogItem {
            kind: CatalogItemKind::Song,
            id: name.into(),
            title: name.into(),
            subtitle: String::new(),
            artist: None,
            artist_id: None,
            album: None,
            album_id: None,
            duration: None,
            thumbnail: None,
            video_id: Some(name.into()),
            explicit: false,
            unavailable: false,
            color: None,
        }
    }

    fn turn_to(shell: &Entity<Shell>, album: &str, songs: &[&str], cx: &mut VisualTestContext) {
        let place = Place::Entity {
            entity: EntityReference::Album(album.into()),
            title: album.into(),
        };
        let page = CatalogPage {
            id: album.into(),
            title: album.into(),
            tracks: songs.iter().map(|name| song(name)).collect(),
            ..Default::default()
        };
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        state.update(cx, |state, cx| {
            *state = ShellState::default();
            state.route = place.key();
            state.page = Some(PageView::from_wire(&page));
            cx.notify();
        });
        cx.run_until_parked();
    }

    #[test]
    fn page_player_projection_keeps_unchanged_song_storage_and_exact_change_detection() {
        let mut shown = Playing::default();
        assert!(!shown.update(None, 0, false, false));
        let track = Some(("fixture", Some("synthetic-artwork")));
        assert!(shown.update(track, 1, false, true));
        let pointers = |shown: &Playing| {
            let (id, picture) = shown.song.as_ref().unwrap();
            (id.as_ptr(), picture.as_ref().unwrap().as_ptr())
        };
        let original = pointers(&shown);
        assert!(!shown.update(track, 1, false, true));
        assert_eq!(pointers(&shown), original);
        assert!(shown.update(track, 2, false, true)); // fresh artwork request
        assert!(shown.update(track, 2, true, true)); // playing state
        assert!(shown.update(track, 2, true, false)); // transport availability
        assert_eq!(
            pointers(&shown),
            original,
            "scalar changes reuse owned song fields"
        );
        assert!(!shown.update(track, 2, true, false));

        let new_picture = Some(("fixture", Some("replacement-artwork")));
        assert!(shown.update(new_picture, 2, true, false));
        assert!(!shown.update(new_picture, 2, true, false));
        assert!(shown.update(Some(("replacement-song", None)), 2, true, false));
        assert_eq!(shown.song.as_ref().unwrap().0, "replacement-song");
        assert!(shown.update(None, 2, false, false));
        assert!(!shown.update(None, 2, false, false));
    }

    /// The window on an album of two songs, with no service or web host behind it.
    fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
        std::env::set_var("GOOSIC_SERVICE_PATH", "/nowhere/goosic-service");
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            crate::artwork::install(cx);
            crate::updater::install(cx);
            goosic_gpui_kit::init(cx);
            quick_actions::init(cx);
            crate::preferences::Preferences::hold(cx);
            cx.set_global(Theme::new(false));
        });
        let session = cx.update(Session::start);
        let (shell, cx) = cx.add_window_view(|window, cx| Shell::new(session, window, cx));
        // Nothing moves, or what a test finds would hang on how fast the machine is. The window
        // takes its theme once more as it opens, so a theme set before that would be lost.
        cx.update(|window, cx| {
            let mut theme = cx.global::<Theme>().clone();
            theme.reduce_motion = true;
            cx.set_global(theme);
            window.refresh();
        });
        turn_to(&shell, "first", &["one", "two"], cx);
        (shell, cx)
    }

    fn two_accounts() -> goosic_protocol::AccountsSnapshot {
        let account = |id: &str, name: &str| goosic_protocol::AccountSummary {
            id: id.into(),
            webkit_profile_id: id.into(),
            display_name: name.into(),
            email: None,
            channel: None,
            avatar_url: None,
        };
        goosic_protocol::AccountsSnapshot {
            epoch: 1,
            active_account_id: Some("a".into()),
            accounts: vec![account("a", "Ada"), account("b", "Grace")],
        }
    }

    fn asking_who(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
        shell.read_with(cx, |shell, cx| {
            let dialog = shell.dialog.as_ref();
            dialog.is_some_and(|dialog| matches!(dialog.read(cx).ask(), Ask::Who))
        })
    }

    #[gpui::test]
    fn who_is_listening_is_asked_once_as_goosic_opens_when_wanted(cx: &mut TestAppContext) {
        for (wanted, saved) in [(false, true), (true, false), (true, true)] {
            let (shell, cx) = open(cx);
            cx.update(|_, cx| cx.set_global(AskWho(wanted)));
            let learn = |known: bool, cx: &mut VisualTestContext| {
                shell.update(cx, |shell, cx| {
                    shell.dialog = None;
                    shell.state.update(cx, |state, cx| {
                        state.accounts = known.then(|| match saved {
                            true => two_accounts(),
                            false => Default::default(),
                        });
                        state.accounts_failed = false;
                        cx.notify();
                    });
                    cx.notify();
                });
                cx.run_until_parked();
            };
            learn(false, cx);
            assert!(!asking_who(&shell, cx), "before the accounts are known");
            learn(true, cx);
            assert_eq!(asking_who(&shell, cx), wanted && saved);
            if wanted && saved {
                for shown in ["person-Ada", "person-Grace", "person-Guest"] {
                    assert!(cx.debug_bounds(shown).is_some(), "{shown}");
                }
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
                assert!(!asking_who(&shell, cx), "asked only once");
            }
        }
    }

    #[gpui::test]
    fn choosing_who_is_listening_changes_the_account(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.state.update(cx, |state, _| {
                state.accounts = Some(two_accounts());
                state.accounts_failed = false;
            });
            shell.open_dialog(Ask::Who, window, cx);
        });
        cx.run_until_parked();
        assert!(asking_who(&shell, cx));
        let at = cx.debug_bounds("person-Grace").unwrap().center();
        cx.simulate_click(at, Default::default());
        cx.run_until_parked();
        assert!(!asking_who(&shell, cx));
        // There is no service here to change it, so what is heard is that it was asked.
        let notice = shell.read_with(cx, |shell, _| shell.notice.clone());
        assert_eq!(
            notice.as_deref(),
            Some("Goosic couldn't switch accounts. Try again.")
        );
    }

    #[gpui::test]
    fn the_library_picker_is_the_same_one_from_list_to_list(cx: &mut TestAppContext) {
        use goosic_gpui::state::Section;
        use goosic_protocol::CatalogPage;
        let (shell, cx) = open(cx);
        cx.simulate_accessibility_activation();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let picker = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                let mut nodes = tree["nodes"].as_object().unwrap().iter();
                nodes
                    .find(|(_, node)| {
                        node["aria"]["role"] == "RadioGroup" && node["aria"]["label"] == "Library"
                    })
                    // The key is only the node's place in this frame's tree; this comes from the
                    // element's id and those above it.
                    .map(|(_, node)| node["accesskit_id"].clone())
            })
        };
        let show = |section: Section, cx: &mut VisualTestContext| {
            state.update(cx, |state, cx| {
                state.route = Place::Library(section).key();
                state.page = Some(PageView::from_wire(&CatalogPage {
                    title: section.label().into(),
                    ..Default::default()
                }));
                cx.notify();
            });
            cx.run_until_parked();
        };
        state.update(cx, |state, _| {
            state.accounts = Some(goosic_protocol::AccountsSnapshot {
                epoch: 1,
                active_account_id: Some("example".into()),
                accounts: vec![goosic_protocol::AccountSummary {
                    id: "example".into(),
                    webkit_profile_id: "fixture".into(),
                    display_name: "Example".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
            });
            state.accounts_failed = false;
        });
        // A picker drawn under a new id loses its focus, and its lift has nowhere to slide from.
        show(Section::Playlists, cx);
        let first = picker(cx).expect("the picker over the playlists");
        show(Section::Albums, cx);
        assert_eq!(picker(cx), Some(first.clone()));
        // A list on its way has the same picker over its placeholders.
        state.update(cx, |state, cx| {
            state.hear(goosic_gpui::web_host::protocol::Event::Ready {
                engine: goosic_gpui::web_host::protocol::Engine::WKWebView,
            });
            let _ = state.load_route(Place::Library(Section::Artists).key(), true, None);
            assert!(state.loading().is_some());
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(picker(cx), Some(first));
    }

    #[gpui::test]
    fn the_background_is_adjusted_over_home_and_takes_a_dropped_picture(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let (state, view) = shell.read_with(cx, |s, _| (s.state.clone(), s.backgrounds.clone()));
        let to = |route: Route, cx: &mut VisualTestContext| {
            state.update(cx, |state, cx| {
                state.route = route.raw_value().into();
                cx.notify();
            });
            cx.run_until_parked();
        };
        to(Route::Home, cx);
        assert!(cx.debug_bounds("background-bar").is_none());
        shell.update_in(cx, |shell, window, cx| shell.adjust_background(window, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("background-bar").is_some());
        // The page behind a photo is drawn light on dark, and only where the photo is.
        view.update(cx, |view, cx| view.hold_test_photo(cx));
        cx.run_until_parked();
        shell.read_with(cx, |shell, cx| assert!(shell.photo_tint(cx).is_some()));
        // Going on battery changes the glass, not the listener's photo.
        cx.update(|_, cx| crate::power::simulate_auto_power(true, cx));
        cx.run_until_parked();
        shell.read_with(cx, |shell, cx| {
            assert!(cx.global::<Theme>().performance && shell.photo_tint(cx).is_some());
        });
        cx.update(|_, cx| crate::power::simulate_auto_power(false, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert!(cx.debug_bounds("background-bar").is_none());
        to(Route::Settings, cx);
        shell.read_with(cx, |shell, cx| assert!(shell.photo_tint(cx).is_none()));

        to(Route::Home, cx);
        let paths = gpui::ExternalPaths(["/nowhere/picture.png".into()].into_iter().collect());
        let position = gpui::point(px(300.), px(300.));
        cx.simulate_event(gpui::FileDropEvent::Entered { position, paths });
        cx.simulate_event(gpui::FileDropEvent::Submit { position });
        cx.run_until_parked();
        shell.read_with(cx, |shell, cx| {
            let view = shell.backgrounds.read(cx);
            // A test keeps nothing, so the drop is refused and the photo that was there stays.
            assert!(view.adjusting() && view.has_photo());
            assert!(view.error().is_some());
        });
    }

    /// Words ran through the button that expands the sidebar: over artwork nothing faded.
    #[gpui::test]
    fn what_scrolls_under_the_title_bar_goes_behind_the_artwork(cx: &mut TestAppContext) {
        let (client, _, mode) = crate::artwork::synthetic_artwork_client();
        mode.store(1, std::sync::atomic::Ordering::SeqCst);
        let (shell, cx) = open(cx);
        cx.update(|_, cx| {
            cx.set_http_client(client);
            cx.global_mut::<Theme>().reduce_motion = true;
        });
        cx.simulate_resize(gpui::size(px(740.), px(820.)));
        let (state, player) = shell.read_with(cx, |s, _| (s.state.clone(), s.player.clone()));
        state.update(cx, |state, cx| {
            state.route = Route::Settings.raw_value().into();
            cx.notify();
        });
        player.update(cx, |player, cx| {
            player.song = Some(Track {
                id: "one".into(),
                video_id: "one".into(),
                title: "One".into(),
                subtitle: String::new(),
                artist: String::new(),
                artist_id: None,
                album: String::new(),
                album_id: None,
                duration: String::new(),
                explicit: false,
                unavailable: false,
                is_video: false,
                thumbnail: Some("https://lh3.googleusercontent.com/synthetic=s226".into()),
            });
            cx.notify();
        });
        cx.run_until_parked();
        let to = |scrolled: f32, cx: &mut VisualTestContext| {
            shell.update(cx, |shell, cx| {
                shell.scroll.set_offset(gpui::point(px(0.), px(-scrolled)));
                cx.notify();
            });
            cx.run_until_parked();
            cx.debug_bounds("title-veil")
        };
        assert!(to(0., cx).is_none());
        let veil = to(140., cx).expect("the artwork over what has scrolled");
        assert_eq!(veil.origin, gpui::point(px(0.), px(0.)));
        assert_eq!(veil.size, gpui::size(px(740.), Size::TITLE_BAR));
        assert!(to(0., cx).is_none());
    }

    #[gpui::test]
    fn empty_up_next_centers_in_both_the_floating_and_docked_inspector(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        if shell.read_with(cx, |shell, cx| {
            shell
                .dialog
                .as_ref()
                .is_some_and(|d| matches!(d.read(cx).ask(), Ask::WhatsNew | Ask::Christmas))
        }) {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        shell.update_in(cx, |shell, _, cx| shell.toggle_panel(Panel::UpNext, cx));
        for (width, height) in [(552., 560.), (1280., 800.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            cx.run_until_parked();
            shell.read_with(cx, |shell, cx| {
                assert!(shell.state.read(cx).queue().entries.is_empty());
                assert_eq!(shell.panel, Some(Panel::UpNext));
            });
            let viewport = cx.debug_bounds("queue-empty-viewport").unwrap();
            let content = cx.debug_bounds("queue-empty-content").unwrap();
            // The narrow inspector is above the floating player; the docked inspector
            // is beside it. Neither needs a second, invented bottom inset.
            assert!(viewport.top() >= Size::TITLE_BAR && viewport.bottom() <= px(height));
            assert!(content.top() >= viewport.top() && content.bottom() <= viewport.bottom());
            assert!(content.left() >= viewport.left() && content.right() <= viewport.right());
            assert!((content.center().y - viewport.center().y).abs() <= px(1.));
        }
    }

    #[gpui::test]
    fn library_find_resets_on_scope_change_and_the_order_is_kept(cx: &mut TestAppContext) {
        use goosic_gpui::state::Section;
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot};
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        cx.simulate_accessibility_activation();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let page = |title: &str| {
            let mut album = song(title);
            album.kind = CatalogItemKind::Album;
            album.id = format!("album-{title}");
            album.video_id = None;
            album.subtitle = "Synthetic curator".into();
            album
        };
        let source = CatalogPage {
            shelves: vec![CatalogShelf {
                id: "fixture".into(),
                title: "Albums".into(),
                items: vec![page("Quiet Morning"), page("Evening Water")],
                layout: ShelfLayout::Cards,
            }],
            ..Default::default()
        };
        let profile = |id: u128, cx: &mut VisualTestContext| {
            let id = uuid::Uuid::from_u128(id).to_string();
            state.update(cx, |s, cx| {
                s.accounts = Some(AccountsSnapshot {
                    epoch: 1,
                    active_account_id: Some(id.clone()),
                    accounts: vec![AccountSummary {
                        id: id.clone(),
                        webkit_profile_id: id,
                        display_name: "Synthetic user".into(),
                        email: None,
                        channel: None,
                        avatar_url: None,
                    }],
                });
                s.accounts_failed = false;
                s.hear(Event::Ready {
                    engine: Engine::WKWebView,
                });
                s.route = Place::Library(Section::Albums).key();
                let mut page = PageView::from_wire(&source);
                page.truncated = true; // partial even without an advanceable cursor
                s.page = Some(page);
                s.next_cursor = None;
                cx.notify();
            });
            cx.run_until_parked();
        };
        let has = |role: &str, label: &str, cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["role"] == role && n["aria"]["label"] == label)
            })
        };
        let position = |label: &str, cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .find(|node| {
                        node["aria"]["role"] == "ListItem" && node["aria"]["label"] == label
                    })
                    .and_then(|node| node["aria"]["position_in_set"].as_u64())
            })
        };
        let set_title_order = |by_title: bool, cx: &mut VisualTestContext| {
            shell.update_in(cx, |shell, window, cx| {
                shell.choose(Choice::LibraryByTitle(by_title), window, cx)
            });
            cx.run_until_parked();
        };
        profile(111, cx);
        assert!(has("TextInput", "Find in Library", cx));
        assert!(has("Button", "Sort: Library Order", cx));
        assert_eq!(position("Evening Water", cx), Some(2));
        set_title_order(true, cx);
        assert_eq!(position("Evening Water", cx), Some(1));
        assert!(has("Button", "Sort: Title A–Z", cx));
        // By title the first can be on the last page, so the rest is read without being asked for.
        state.update(cx, |s, cx| {
            s.next_cursor = Some("sort-only".into());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(has("Status", "Sorting your albums… 2 so far", cx));
        assert!(!has("Button", "Load more items", cx));
        state.update(cx, |s, cx| {
            s.next_cursor = None;
            cx.notify();
        });
        cx.run_until_parked();
        set_title_order(false, cx);
        assert_eq!(position("Evening Water", cx), Some(2));
        shell.update_in(cx, |shell, window, cx| {
            shell.press(Shortcut::Find, window, cx)
        });
        cx.simulate_keystrokes("w a t e r");
        cx.run_until_parked();
        assert!(has("Status", "1 match in loaded albums", cx));
        assert!(has("ListItem", "Evening Water", cx));
        assert!(!has("ListItem", "Quiet Morning", cx));
        // A continuation arriving/available does not shift the card action or silently fetch
        // every page because a filter leaves a short grid near the scroll edge.
        state.update(cx, |s, cx| {
            s.next_cursor = Some("17".into());
            cx.notify();
        });
        cx.run_until_parked();
        assert!(has("Button", "Load more items", cx));
        assert!(!state.read_with(cx, |s, _| s.loading_more()));
        cx.simulate_keystrokes("z");
        cx.run_until_parked();
        assert!(has("Status", "No matches in loaded albums", cx));
        assert!(!has("Status", "No albums yet", cx));
        state.update(cx, |s, cx| {
            s.next_cursor = None;
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(has("ListItem", "Quiet Morning", cx));
        cx.simulate_keystrokes("q u i e t");
        cx.run_until_parked();
        assert!(!has("ListItem", "Evening Water", cx));
        // The order is kept, for every section and every account on this device.
        set_title_order(true, cx);
        assert!(shell.read_with(cx, |shell, _| shell.library_matches.cached()));
        profile(222, cx); // same route, different owner
        assert!(!shell.read_with(cx, |shell, _| shell.library_matches.cached()));
        assert_eq!(position("Evening Water", cx), Some(1));
        state.update(cx, |s, cx| {
            s.route = Place::Library(Section::Artists).key();
            cx.notify();
        });
        cx.run_until_parked();
        profile(222, cx);
        assert_eq!(position("Evening Water", cx), Some(1));
        cx.update(|_, cx| assert!(crate::preferences::Preferences::get(cx).library_by_title));
        assert!(has("ListItem", "Evening Water", cx));
        shell.read_with(cx, |shell, cx| {
            assert!(shell.library_find.read(cx).text().is_empty())
        });
        shell.update_in(cx, |shell, window, cx| {
            shell.press(Shortcut::Find, window, cx)
        });
        cx.simulate_keystrokes("w a t e r");
        cx.run_until_parked();
        let at = cx
            .debug_bounds("catalog-card")
            .expect("one visible match")
            .center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
        let expected = Place::Entity {
            entity: EntityReference::Album("album-Evening Water".into()),
            title: "Evening Water".into(),
        }
        .key();
        assert_eq!(shell.read_with(cx, |shell, cx| shell.at(cx)), expected);
        assert!(!shell.read_with(cx, |shell, _| shell.library_matches.cached()));
    }

    #[gpui::test]
    fn obsolete_library_card_accessibility_node_never_opens_its_replacement(
        cx: &mut TestAppContext,
    ) {
        use goosic_gpui::state::Section;
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot};

        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let album = |id: &str, title: &str| {
            let mut card = song(title);
            card.id = id.into();
            card.kind = CatalogItemKind::Album;
            card.video_id = None;
            card
        };
        const A: &str = "MPREb_fixture_a";
        const B: &str = "MPREb_fixture_b";
        let route = Place::Library(Section::Albums).key();
        let profile = uuid::Uuid::from_u128(71).to_string();
        let shelf = |items: Vec<CatalogItem>| {
            PageView::from_wire(&CatalogPage {
                shelves: vec![CatalogShelf {
                    id: "fixture".into(),
                    title: "Albums".into(),
                    items,
                    layout: ShelfLayout::Cards,
                }],
                ..Default::default()
            })
        };
        state.update(cx, |s, cx| {
            s.accounts = Some(AccountsSnapshot {
                epoch: 1,
                active_account_id: Some(profile.clone()),
                accounts: vec![AccountSummary {
                    id: profile.clone(),
                    webkit_profile_id: profile.clone(),
                    display_name: "Synthetic listener".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
            });
            s.accounts_failed = false;
            s.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            s.stay_here();
            s.route = route.clone();
            // The wire page deduplicates duplicate card IDs; identity does not change that rule.
            s.page = Some(shelf(vec![album(A, "Album A"), album(A, "Album A")]));
            s.next_cursor = None;
            s.take_orders();
            cx.notify();
        });
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let ids = |title: &str, cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let json = window.debug_a11y_tree_json().unwrap();
                let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .filter(|node| {
                        node["aria"]["role"] == "ListItem" && node["aria"]["label"] == title
                    })
                    .filter_map(|node| {
                        let id = node["accesskit_id"].as_str()?.parse().ok()?;
                        Some(accesskit::NodeId(id))
                    })
                    .collect::<Vec<_>>()
            })
        };
        let a = ids("Album A", cx);
        assert_eq!(a.len(), 1);

        // B arriving before A should not change A's identity, even if the source order moved.
        state.update(cx, |s, cx| {
            s.page = Some(shelf(vec![album(B, "Album B"), album(A, "Album A")]));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(ids("Album A", cx), a);

        // On the same account, route and section, replace the old card entirely.
        state.update(cx, |s, cx| {
            s.page = Some(shelf(vec![album(B, "Album B")]));
            s.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(ids("Album A", cx).is_empty());
        let b = ids("Album B", cx);
        assert_eq!(b.len(), 1);
        assert_ne!(a, b);
        release_a11y_click(cx, a[0]);
        assert_eq!(shell.read_with(cx, |shell, cx| shell.at(cx)), route);

        // The same shelf/card ID on another verified account gets a new UI identity.
        let other = uuid::Uuid::from_u128(72).to_string();
        state.update(cx, |s, cx| {
            s.accounts = Some(AccountsSnapshot {
                epoch: 2,
                active_account_id: Some(other.clone()),
                accounts: vec![AccountSummary {
                    id: other.clone(),
                    webkit_profile_id: other.clone(),
                    display_name: "Other listener".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
            });
            s.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            s.stay_here();
            s.route = route.clone();
            s.page = Some(shelf(vec![album(B, "Album B")]));
            s.next_cursor = None;
            s.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        let current = ids("Album B", cx);
        assert_eq!(current.len(), 1);
        assert_ne!(b, current);
        release_a11y_click(cx, b[0]);
        assert_eq!(shell.read_with(cx, |shell, cx| shell.at(cx)), route);
        // Even when a later snapshot reuses the same profile and epoch, the account ID
        // is part of its verified scope and must replace the old card identity.
        state.update(cx, |s, cx| {
            let accounts = s.accounts.as_mut().unwrap();
            accounts.accounts[0].id = "new-account-id".into();
            accounts.active_account_id = Some("new-account-id".into());
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(
            state.read_with(cx, |s, _| s.sidebar_pin_scope().unwrap().account_id),
            "new-account-id"
        );
        let new_owner = ids("Album B", cx);
        assert_eq!(new_owner.len(), 1);
        assert_ne!(current, new_owner);
        release_a11y_click(cx, current[0]);
        assert_eq!(shell.read_with(cx, |shell, cx| shell.at(cx)), route);
        release_a11y_click(cx, new_owner[0]);
        let expected = Place::Entity {
            entity: EntityReference::Album(B.into()),
            title: "Album B".into(),
        }
        .key();
        assert_eq!(shell.read_with(cx, |shell, cx| shell.at(cx)), expected);
    }

    #[gpui::test]
    fn what_stands_on_a_page_is_drawn_again_when_its_words_change(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        cx.run_until_parked();
        let seen = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| (shell.light_words, shell.builds(cx)))
        };
        let (words, before) = seen(cx);
        assert_eq!(words, None);
        // An artist's page has a colour, and only the page hears that this is one now.
        let page = CatalogPage {
            title: "Artist".into(),
            artist: Some(Default::default()),
            ..Default::default()
        };
        let place = Place::Entity {
            entity: EntityReference::Artist("artist".into()),
            title: "Artist".into(),
        };
        shell.update(cx, |shell, cx| {
            shell.state.update(cx, |state, _| {
                state.stay_here();
                state.route = place.key();
                state.page = Some(PageView::from_wire(&page));
            });
            shell.page_layer.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();
        let (words, after) = seen(cx);
        assert_eq!(words, Some(true));
        assert!(
            after[1] > before[1] && after[2] > before[2],
            "{before:?} {after:?}"
        );
    }

    #[gpui::test]
    fn library_back_restores_one_hop_results_but_fresh_open_and_epoch_change_do_not(
        cx: &mut TestAppContext,
    ) {
        use goosic_gpui::state::Section;
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot};
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        cx.simulate_accessibility_activation();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let section = Place::Library(Section::Albums).key();
        let album = |title: &str| {
            let mut item = song(title);
            item.kind = CatalogItemKind::Album;
            item.id = format!("album-{title}");
            item.video_id = None;
            item
        };
        let shelf = CatalogPage {
            shelves: vec![CatalogShelf {
                id: "fixture".into(),
                title: "Albums".into(),
                items: vec![album("Quiet Morning"), album("Evening Water")],
                layout: ShelfLayout::Cards,
            }],
            ..Default::default()
        };
        let destination = Place::Entity {
            entity: EntityReference::Album("album-Evening Water".into()),
            title: "Evening Water".into(),
        }
        .key();
        let owner = uuid::Uuid::from_u128(111);
        state.update(cx, |s, cx| {
            s.accounts = Some(AccountsSnapshot {
                epoch: 1,
                active_account_id: Some(owner.to_string()),
                accounts: vec![AccountSummary {
                    id: owner.to_string(),
                    webkit_profile_id: owner.to_string(),
                    display_name: "Synthetic person".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
            });
            s.accounts_failed = false;
            s.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            s.stay_here();
            s.route = section.clone();
            s.history = vec![Route::Home.raw_value().into()];
            s.page = Some(PageView::from_wire(&shelf));
            s.next_cursor = None;
            cx.notify();
        });
        cx.run_until_parked();

        let view = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| {
                (
                    shell.library_find.read(cx).text().to_owned(),
                    shell.library_return.is_some(),
                )
            })
        };
        let filter = |cx: &mut VisualTestContext| {
            shell.update_in(cx, |shell, window, cx| {
                shell.press(Shortcut::Find, window, cx);
            });
            cx.simulate_keystrokes("w a t e r");
            cx.run_until_parked();
            assert_eq!(view(cx), ("water".into(), false));
        };
        let click_card = |cx: &mut VisualTestContext| {
            let at = cx
                .debug_bounds("catalog-card")
                .expect("visible matched album")
                .center();
            cx.simulate_click(at, gpui::Modifiers::none());
            cx.run_until_parked();
            assert_eq!(shell.read_with(cx, |shell, cx| shell.at(cx)), destination);
            assert_eq!(view(cx), ("".into(), true));
        };
        let back = |cx: &mut VisualTestContext| {
            shell.update_in(cx, |shell, window, cx| {
                shell.press(Shortcut::Back, window, cx)
            });
            cx.run_until_parked();
        };
        // There is no real service: the first actual card Open fails, and Back cancels it.
        filter(cx);
        click_card(cx);
        assert_eq!(state.read_with(cx, |s, _| s.route.clone()), section);
        back(cx);
        assert_eq!(view(cx), ("water".into(), false));

        let arrived_at_album = |cx: &mut VisualTestContext| {
            // Simulate exactly the state navigation would produce on a successful card
            // reply. Card activation and Back above/below still exercise real Shell actions.
            state.update(cx, |s, cx| {
                s.stay_here();
                s.history.push(section.clone());
                s.route = destination.clone();
                s.page = Some(PageView::from_wire(&CatalogPage::default()));
                s.next_cursor = None;
                cx.notify();
            });
            cx.run_until_parked();
        };
        let arrived_at_library = |from_back: bool, cx: &mut VisualTestContext| {
            // A successful return replaces the view, not the previous card indices/cursor.
            state.update(cx, |s, cx| {
                s.stay_here();
                if from_back {
                    s.history.pop();
                } else {
                    s.history.push(destination.clone());
                }
                s.route = section.clone();
                let mut changed = shelf.clone();
                changed.shelves[0].items.swap(0, 1);
                s.page = Some(PageView::from_wire(&changed));
                s.next_cursor = None;
                cx.notify();
            });
            cx.run_until_parked();
        };
        click_card(cx);
        arrived_at_album(cx);
        back(cx);
        assert!(view(cx).1, "await matching Back completion");
        arrived_at_library(true, cx);
        assert_eq!(view(cx), ("water".into(), false));
        let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
        assert!(tree.contains("1 match") && tree.contains("Evening Water"));
        assert!(!tree.contains("Quiet Morning"));

        click_card(cx);
        arrived_at_album(cx);
        // Choosing Library directly is a new visit, not Back.
        shell.update_in(cx, |shell, window, cx| {
            shell.go(Destination::Library(Section::Albums), window, cx)
        });
        cx.run_until_parked();
        arrived_at_library(false, cx);
        assert_eq!(view(cx), ("".into(), false));

        filter(cx);
        click_card(cx);
        arrived_at_album(cx);
        state.update(cx, |s, cx| {
            // A new confirmed identity epoch, even for the same UUID, invalidates the bookmark.
            s.accounts.as_mut().unwrap().epoch += 1;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!view(cx).1);
        back(cx);
        arrived_at_library(true, cx);
        assert_eq!(view(cx), ("".into(), false));
    }

    #[gpui::test]
    fn artist_biography_stays_reachable_without_songs(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_accessibility_activation();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let name = "Example Artist";
        for has_song in [true, false] {
            let page = CatalogPage {
                id: "UCfixture".into(),
                title: name.into(),
                artist: Some(goosic_protocol::ArtistHeader {
                    description: Some("A biography for this test.".into()),
                    ..Default::default()
                }),
                tracks: has_song.then(|| song("fixture")).into_iter().collect(),
                ..Default::default()
            };
            state.update(cx, |state, cx| {
                state.route = Place::Entity {
                    entity: EntityReference::Artist(page.id.clone()),
                    title: name.into(),
                }
                .key();
                state.page = Some(PageView::from_wire(&page));
                cx.notify();
            });
            cx.run_until_parked();

            let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            let button = |label: &str| {
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .map(|node| &node["aria"])
                    .find(|aria| aria["role"] == "Button" && aria["label"] == label)
            };
            let can_click = |aria: &serde_json::Value| {
                aria["on_action"]
                    .as_array()
                    .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
            };
            assert!(
                button("About").is_some_and(can_click),
                "About should open with or without top songs (has_song={has_song})"
            );
            assert_eq!(can_click(button("Play Example Artist").unwrap()), has_song);
            assert!(button("Subscribe").is_none(), "guest artist page");
        }
    }

    fn focused(cx: &mut VisualTestContext) -> Option<FocusHandle> {
        cx.update(|window, cx| window.focused(cx))
    }

    /// Everything Tab stops at, in its order.
    fn stops(cx: &mut VisualTestContext) -> Vec<FocusHandle> {
        let mut found = Vec::new();
        loop {
            cx.update(|window, cx| window.focus_next(cx));
            cx.run_until_parked();
            let at = focused(cx).unwrap();
            if found.contains(&at) {
                return found;
            }
            found.push(at);
        }
    }

    /// Whether the window acts on a key of its own.
    fn hears(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
        let before = shell.read_with(cx, |shell, _| shell.expanded);
        cx.simulate_keystrokes("secondary-b");
        shell.read_with(cx, |shell, _| shell.expanded) != before
    }

    fn play(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        let track = Track::from_catalog(&song("one"));
        let player = shell.read_with(cx, |shell, _| shell.player.clone());
        player.update(cx, |player, cx| player.show(track.as_ref(), cx));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_window_hears_keys_once_what_had_the_keyboard_is_gone(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let all = stops(cx);
        turn_to(&shell, "second", &[], cx);
        let kept = stops(cx);
        let of_the_page = all.iter().position(|stop| !kept.contains(stop)).unwrap();
        turn_to(&shell, "first", &["one", "two"], cx);
        let row = stops(cx).swap_remove(of_the_page);
        cx.update(|window, cx| window.focus(&row, cx));
        cx.run_until_parked();
        // While it is there the keyboard is its own.
        turn_to(&shell, "first", &["one", "two"], cx);
        assert_eq!(focused(cx), Some(row));
        assert!(hears(&shell, cx));

        turn_to(&shell, "second", &[], cx);
        assert!(hears(&shell, cx), "the page took the keyboard with it");
        let window = shell.read_with(cx, |shell, _| shell.focus.clone());
        assert_eq!(focused(cx).as_ref(), Some(&window));
        cx.simulate_keystrokes("tab");
        assert_ne!(focused(cx), Some(window));
    }

    #[gpui::test]
    fn a_successful_empty_collection_keeps_its_header_and_management(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(1100.)));
        turn_to(&shell, "Empty fixture", &[], cx);
        // These are element IDs, not debug selectors. Inspect the rendered accessibility
        // tree so a generic empty-state message cannot pass in place of the collection.
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let find = |id: &str| {
            tree["nodes"].as_object().unwrap().values().find(|node| {
                node["element_id"]
                    .as_str()
                    .is_some_and(|element| element.contains(id))
            })
        };
        let title = &find("page-title").expect("the collection title remains")["aria"];
        assert_eq!(title["role"], "Heading");
        assert_eq!(title["label"], "Empty fixture");
        let more = &find("page-more").expect("the collection menu remains")["aria"];
        assert_eq!(more["role"], "Button");
        assert_eq!(more["label"], "More");
        let can_click = |aria: &serde_json::Value| {
            aria["on_action"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
        };
        assert!(can_click(more), "the collection menu must work");
        let empty = &find("page-message").expect("the collection explains why it is empty")["aria"];
        assert_eq!(empty["role"], "Status");
        assert_eq!(empty["label"], "No songs yet");
        for id in ["page-play", "page-shuffle"] {
            assert!(
                !can_click(&find(id).expect("transport remains visible")["aria"]),
                "{id} must not start an empty collection"
            );
        }
    }

    #[gpui::test]
    fn artist_toolbar_more_keeps_play_centered_and_uses_original_page_scope(
        cx: &mut TestAppContext,
    ) {
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot, ArtistHeader};
        let (shell, cx) = open(cx);
        // A versioned build may open the startup release notes before this fixture.
        // Dismiss them through the real UI so they do not occlude the toolbar under test.
        cx.run_until_parked();
        if shell.read_with(cx, |shell, cx| {
            shell.dialog.as_ref().is_some_and(|dialog| {
                matches!(dialog.read(cx).ask(), Ask::WhatsNew | Ask::Christmas)
            })
        }) {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        assert!(shell.read_with(cx, |shell, _| shell.dialog.is_none()));
        cx.simulate_accessibility_activation();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let route = Place::Entity {
            entity: EntityReference::Artist("UCfixture".into()),
            title: "Synthetic Artist".into(),
        }
        .key();
        let source = CatalogPage {
            id: "UCfixture".into(),
            title: "Synthetic Artist".into(),
            artist: Some(ArtistHeader {
                description: Some("An invented artist.".into()),
                ..Default::default()
            }),
            tracks: vec![song("fixture-song")],
            ..Default::default()
        };
        let owner = uuid::Uuid::from_u128(123).to_string();
        let has = |role: &str, label: &str, cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|node| node["aria"]["role"] == role && node["aria"]["label"] == label)
            })
        };
        let scope = |signed: bool, cx: &mut VisualTestContext| {
            state.update(cx, |s, cx| {
                s.accounts = Some(if signed {
                    AccountsSnapshot {
                        epoch: 2,
                        active_account_id: Some(owner.clone()),
                        accounts: vec![AccountSummary {
                            id: owner.clone(),
                            webkit_profile_id: owner.clone(),
                            display_name: "Synthetic listener".into(),
                            email: None,
                            channel: None,
                            avatar_url: None,
                        }],
                    }
                } else {
                    AccountsSnapshot::default()
                });
                s.accounts_failed = false;
                s.hear(Event::Ready {
                    engine: Engine::WKWebView,
                });
                s.stay_here();
                s.route = route.clone();
                s.page = Some(PageView::from_wire(&source));
                s.next_cursor = None;
                cx.notify();
            });
            cx.run_until_parked();
        };
        let focused_more = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                tree["gpui_focus"].as_str().is_some_and(|focus| {
                    tree["nodes"][focus]["aria"]["label"] == "More artist options"
                })
            })
        };
        let tab_to_more = |cx: &mut VisualTestContext| {
            for _ in 0..128 {
                if focused_more(cx) {
                    return;
                }
                cx.simulate_keystrokes("tab");
                cx.run_until_parked();
            }
            assert!(focused_more(cx), "More artist options is reachable by Tab");
        };
        let keyboard_open = |cx: &mut VisualTestContext| {
            tab_to_more(cx);
            cx.simulate_keystrokes("enter");
            cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse("enter").unwrap(),
            });
            cx.run_until_parked();
            assert!(has("MenuItem", "Copy Link", cx));
            assert!(has("MenuItem", "Start Radio", cx));
        };
        // The three original hero slots have identical geometry in either profile and More
        // never replaces Subscribe or enters the centered action row.
        for (width, height) in [(552., 560.), (1280., 800.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            scope(false, cx);
            let geometry = |cx: &mut VisualTestContext| {
                let about = cx.debug_bounds("artist-about").expect("About");
                let play = cx.debug_bounds("artist-play").expect("Play");
                let slot = cx
                    .debug_bounds("artist-subscribe-slot")
                    .expect("right slot");
                let more = cx
                    .debug_bounds("artist-toolbar-more")
                    .expect("artist toolbar More");
                assert!(
                    (play.center().x - (about.center().x + slot.center().x) / 2.).abs() <= px(1.)
                );
                assert!(about.right() < play.left() && play.right() < slot.left());
                let caption = cx.update(|window, _| frame::caption_width(window));
                assert!(
                    more.top() >= px(0.)
                        && more.bottom() <= Size::TITLE_BAR
                        && more.right() <= px(width) - caption - Space::L
                );
                assert!(about.top() > more.bottom());
                (about.center(), play.center(), slot.center(), more.center())
            };
            let guest = geometry(cx);
            assert!(!has("Button", "Subscribe", cx));
            // The bubble opens under the whole row, not over the larger Play.
            shell.update_in(cx, |s, w, cx| s.choose(Choice::About, w, cx));
            cx.run_until_parked();
            // Its glass begins above the text.
            let bubble = cx.debug_bounds("about-text").expect("About's text").top() - Space::M;
            let play = cx.debug_bounds("artist-play").expect("Play");
            assert!(bubble >= play.bottom(), "{bubble:?} covers {play:?}");
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(cx.debug_bounds("about-text").is_none());
            cx.simulate_click(guest.3, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(has("MenuItem", "Copy Link", cx));
            assert!(has("MenuItem", "Start Radio", cx));
            assert!(!has("MenuItem", "Subscribe", cx));
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            keyboard_open(cx);
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(
                focused_more(cx),
                "Escape restores the uniquely named toolbar opener"
            );

            scope(true, cx);
            let signed = geometry(cx);
            assert_eq!(guest, signed);
            assert!(has("Button", "Subscribe", cx));
            cx.simulate_click(signed.3, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(has("MenuItem", "Copy Link", cx));
            assert!(has("MenuItem", "Start Radio", cx));
            assert!(
                !has("MenuItem", "Subscribe", cx),
                "the hero already offers this action"
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            keyboard_open(cx);
            // A scope renewal cannot change an open artist menu into the new session's menu.
            state.update(cx, |s, cx| {
                s.accounts.as_mut().unwrap().epoch += 1;
                cx.notify();
            });
            cx.run_until_parked();
            assert!(!shell.read_with(cx, |s, cx| s.menus.read(cx).is_open()));
            assert!(!has("MenuItem", "Copy Link", cx));
            // Focus is not stranded on the removed menu; the new, current opener is reachable.
            tab_to_more(cx);
        }
        // Reject a stale toolbar target at the click boundary too, not just on redraw.
        let old = state.read_with(cx, |s, _| {
            crate::menus::ArtistPageTarget::capture(s).unwrap()
        });
        state.update(cx, |s, cx| {
            s.route = Place::Entity {
                entity: EntityReference::Artist("UCother".into()),
                title: "Another artist".into(),
            }
            .key();
            cx.notify();
        });
        cx.run_until_parked();
        shell.update_in(cx, |shell, window, cx| {
            shell.choose(
                Choice::Menu(
                    crate::menus::Kind::ArtistPage(old),
                    gpui::point(px(200.), px(20.)).into(),
                    false,
                ),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        assert!(!shell.read_with(cx, |s, cx| s.menus.read(cx).is_open()));

        state.update(cx, |s, cx| {
            s.page = Some(PageView::from_wire(&CatalogPage {
                id: "UCother".into(),
                title: "Another artist".into(),
                ..Default::default()
            }));
            cx.notify();
        });
        cx.run_until_parked();
        let more = cx
            .debug_bounds("artist-toolbar-more")
            .expect("a loaded artist route without a hero still has More");
        cx.simulate_click(more.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(has("MenuItem", "Copy Link", cx));
        assert!(has("MenuItem", "Subscribe", cx));
        assert!(!has("MenuItem", "Start Radio", cx));
    }

    #[gpui::test]
    fn history_shares_a_taste_card_whose_pictures_swap(cx: &mut TestAppContext) {
        use goosic_gpui::state::Heard;
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot};
        let (shell, cx) = open(cx);
        cx.run_until_parked();
        if shell.read_with(cx, |shell, _| shell.dialog.is_some()) {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let owner = uuid::Uuid::from_u128(311).to_string();
        let page = PageView::from_wire(&CatalogPage {
            tracks: (0..9).map(|at| song(&format!("fixture{at:04}"))).collect(),
            ..Default::default()
        });
        let songs = page.tracks.clone();
        state.update(cx, |s, cx| {
            s.accounts = Some(AccountsSnapshot {
                epoch: 1,
                active_account_id: Some(owner.clone()),
                accounts: vec![AccountSummary {
                    id: owner.clone(),
                    webkit_profile_id: owner.clone(),
                    display_name: "Synthetic listener".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
            });
            s.accounts_failed = false;
            s.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            s.stay_here();
            s.route = Place::History.key();
            s.page = Some(page);
            s.next_cursor = None;
            s.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        let press = |name: &'static str, cx: &mut VisualTestContext| {
            let at = cx.debug_bounds(name).expect(name).center();
            cx.simulate_click(at, gpui::Modifiers::none());
            cx.run_until_parked();
        };
        press("share-taste", cx);
        assert!(shell.read_with(cx, |shell, cx| {
            let dialog = shell.dialog.as_ref().expect("the card opens");
            matches!(dialog.read(cx).ask(), Ask::TasteCard(_))
        }));
        let picks = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| {
                shell.dialog.as_ref().unwrap().read(cx).taste_picks(cx)
            })
        };
        state.update(cx, |state, cx| {
            state.library.taste = [Heard::Known(songs), Heard::Known(Vec::new())];
            cx.notify();
        });
        cx.run_until_parked();
        let before = picks(cx);
        assert_eq!(before.len(), 6);
        press("taste-swap-0", cx);
        let after = picks(cx);
        assert_ne!(before[0], after[0]);
        assert_eq!(before[1..], after[1..]);
    }

    #[gpui::test]
    fn public_album_and_artist_pin_actions_use_drawn_targets_and_confirmed_scope(
        cx: &mut TestAppContext,
    ) {
        use goosic_gpui::web_host::protocol::{Command, Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot, ArtistHeader};
        use goosic_shell_support::sidebar_pins::PinKey;
        let (shell, cx) = open(cx);
        cx.run_until_parked();
        if shell.read_with(cx, |shell, cx| {
            shell
                .dialog
                .as_ref()
                .is_some_and(|d| matches!(d.read(cx).ask(), Ask::WhatsNew | Ask::Christmas))
        }) {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
        }
        assert!(shell.read_with(cx, |s, _| s.dialog.is_none()));
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        cx.simulate_accessibility_activation();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let owner = uuid::Uuid::from_u128(311);
        let album_id = "MPREb_fixture";
        let artist_id = "UC0000000000000000000001";
        let album = PinKey::album(album_id).unwrap();
        let artist = PinKey::artist(artist_id).unwrap();
        let card = |id: &str, title: &str, kind: CatalogItemKind| {
            let mut item = song(title);
            item.id = id.to_owned();
            item.kind = kind;
            item.video_id = None;
            item
        };
        let home = CatalogPage {
            shelves: vec![CatalogShelf {
                id: "fixture".into(),
                title: "Public collection".into(),
                items: vec![
                    card(album_id, "Public Album", CatalogItemKind::Album),
                    card(artist_id, "Public Artist", CatalogItemKind::Artist),
                ],
                layout: ShelfLayout::Cards,
            }],
            ..Default::default()
        };
        state.update(cx, |s, cx| {
            s.accounts = Some(AccountsSnapshot {
                epoch: 1,
                active_account_id: Some(owner.to_string()),
                accounts: vec![AccountSummary {
                    id: owner.to_string(),
                    webkit_profile_id: owner.to_string(),
                    display_name: "Synthetic listener".into(),
                    email: None,
                    channel: None,
                    avatar_url: None,
                }],
            });
            s.accounts_failed = false;
            s.hear(Event::Ready {
                engine: Engine::WKWebView,
            });
            s.stay_here();
            s.route = Route::Home.raw_value().into();
            s.page = Some(PageView::from_wire(&home));
            s.next_cursor = None;
            s.take_orders();
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(
            state.read_with(cx, |s, _| s.sidebar_pin_scope().unwrap().profile),
            owner
        );

        // Dragged from the page to the sidebar and out again. These are the first card, a row that
        // is not a pin, the first pin, and the middle of the page.
        let drag = |from: (f32, f32), to: (f32, f32), cx: &mut VisualTestContext| {
            let at = |(x, y): (f32, f32)| gpui::point(px(x), px(y));
            let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_down(at(from), left, none);
            cx.simulate_mouse_move(at((from.0 - 8., from.1)), left, none);
            cx.simulate_mouse_move(at(to), left, none);
            cx.run_until_parked();
            cx.simulate_mouse_up(at(to), left, none);
            cx.run_until_parked();
            cx.update(|_, cx| {
                let pins = &crate::preferences::Preferences::get(cx).sidebar_playlist_pins;
                let keys = pins.list(owner).iter().map(|pin| pin.key.clone());
                keys.collect::<Vec<_>>()
            })
        };
        assert_eq!(drag((320., 260.), (100., 300.), cx), [album.clone()]);
        let first = format!("pin-Album-{album_id}");
        let first: &'static str = Box::leak(first.into_boxed_str());
        let pin = cx.debug_bounds(first).expect("it is pinned").center();
        let pin = (pin.x.into(), pin.y.into());
        assert_eq!(
            drag((500., 260.), pin, cx),
            [artist.clone(), album.clone()],
            "a new one takes the place it is dropped on"
        );
        assert_eq!(drag(pin, (700., 700.), cx), [album.clone()]);
        assert!(drag(pin, (700., 700.), cx).is_empty());

        let ax = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                serde_json::from_str::<serde_json::Value>(&window.debug_a11y_tree_json().unwrap())
                    .unwrap()
            })
        };
        let tab_to = |name: &str, by_id: bool, cx: &mut VisualTestContext| {
            for _ in 0..160 {
                let tree = ax(cx);
                if tree["gpui_focus"].as_str().is_some_and(|id| {
                    let node = &tree["nodes"][id];
                    if by_id {
                        node["element_id"]
                            .as_str()
                            .is_some_and(|id| id.contains(name))
                    } else {
                        node["aria"]["label"] == name
                    }
                }) {
                    return;
                }
                cx.simulate_keystrokes("tab");
                cx.run_until_parked();
            }
            panic!("{name} should be keyboard reachable");
        };
        let highlight = |label: &str, cx: &mut VisualTestContext| {
            for _ in 0..30 {
                let tree = ax(cx);
                if tree["active_descendant_focus"]
                    .as_str()
                    .is_some_and(|id| tree["nodes"][id]["aria"]["label"] == label)
                {
                    return;
                }
                cx.simulate_keystrokes("down");
                cx.run_until_parked();
            }
            panic!("{label} should appear in the open menu");
        };
        let action = |label: &str, cx: &mut VisualTestContext| {
            highlight(label, cx);
            let before = state.read_with(cx, |s, _| (s.route.clone(), s.queue()));
            state.update(cx, |s, _| {
                s.take_orders();
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            assert_eq!(
                state.read_with(cx, |s, _| (s.route.clone(), s.queue())),
                before
            );
            let orders = state.update(cx, |s, _| s.take_orders());
            assert!(!orders.iter().any(|order| matches!(
                order,
                goosic_gpui::state::Order::Play(_)
                    | goosic_gpui::state::Order::SeekToStart
                    | goosic_gpui::state::Order::Quiet
                    | goosic_gpui::state::Order::StopForSleep
                    | goosic_gpui::state::Order::Host(
                        Command::Read { .. } | Command::Change { .. }
                    )
            )));
        };
        let card_menu = |name: &str, cx: &mut VisualTestContext| {
            tab_to(name, false, cx);
            cx.simulate_keystrokes("shift-f10");
            cx.run_until_parked();
        };
        let more = |name: &str, by_id: bool, cx: &mut VisualTestContext| {
            tab_to(name, by_id, cx);
            cx.simulate_keystrokes("enter");
            cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse("enter").unwrap(),
            });
            cx.run_until_parked();
        };
        let pinned = |key: &PinKey, cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                crate::preferences::Preferences::get(cx)
                    .sidebar_playlist_pins
                    .list(owner)
                    .iter()
                    .find(|pin| &pin.key == key)
                    .cloned()
            })
        };

        // The actual rendered CardAction offers a safe local pin, using the catalog title.
        card_menu("Public Album", cx);
        action("Pin to sidebar", cx);
        assert_eq!(
            pinned(&album, cx).unwrap().title.as_deref(),
            Some("Public Album")
        );

        // A lost/renewed scope cannot turn highlighted Pin into another menu action.
        card_menu("Public Artist", cx);
        highlight("Pin to sidebar", cx);
        state.update(cx, |s, cx| {
            s.accounts.as_mut().unwrap().epoch += 1;
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(pinned(&artist, cx).is_none());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        card_menu("Public Artist", cx);
        action("Pin to sidebar", cx);
        assert_eq!(
            pinned(&artist, cx).unwrap().title.as_deref(),
            Some("Public Artist")
        );
        assert!(pinned(&album, cx).is_some());

        // Each detail toolbar uses the actual settled entity and can unpin by the same key.
        for (entity, title, key) in [
            (
                EntityReference::Album(album_id.into()),
                "Public Album",
                &album,
            ),
            (
                EntityReference::Artist(artist_id.into()),
                "Public Artist",
                &artist,
            ),
        ] {
            let is_artist = matches!(&entity, EntityReference::Artist(_));
            state.update(cx, |s, cx| {
                s.stay_here();
                s.route = Place::Entity {
                    entity: entity.clone(),
                    title: title.into(),
                }
                .key();
                s.page = Some(PageView::from_wire(&CatalogPage {
                    id: key.id().into(),
                    title: title.into(),
                    tracks: vec![song("fixture")],
                    artist: is_artist.then(ArtistHeader::default),
                    ..Default::default()
                }));
                s.next_cursor = None;
                cx.notify();
            });
            cx.run_until_parked();
            if is_artist {
                more("More artist options", false, cx);
            } else {
                more("page-more", true, cx);
            }
            action("Unpin from sidebar", cx);
            assert!(pinned(key, cx).is_none());
        }
        // All operations were local preferences, not any personal-library mutation.
        assert!(
            !state.update(cx, |s, _| s.take_orders().iter().any(|order| matches!(
                order,
                goosic_gpui::state::Order::Host(Command::Change { .. })
            )))
        );
    }

    #[gpui::test]
    fn the_full_players_more_button_opens_its_menu(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(800.)));
        let (state, player) = shell.read_with(cx, |s, _| (s.state.clone(), s.player.clone()));
        let track = Track::from_catalog(&song("layout-fixture")).unwrap();
        state.update(cx, |s, cx| {
            s.enqueue(track.clone(), false);
            cx.notify();
        });
        player.update(cx, |player, cx| player.show(Some(&track), cx));
        shell.update_in(cx, |shell, window, cx| {
            shell.dialog = None;
            shell.choose(Choice::FullPlayer, window, cx)
        });
        for _ in 0..90 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
            cx.update(|window, _| window.refresh());
        }
        cx.run_until_parked();
        let column = cx.debug_bounds("full-transport-column").expect("controls");
        let more = gpui::point(column.right() - px(16.), column.top() + px(16.));
        cx.simulate_click(more, gpui::Modifiers::none());
        cx.run_until_parked();
        let menus = shell.read_with(cx, |shell, _| shell.menus.clone());
        menus.read_with(cx, |menus, _| assert!(menus.is_open() && menus.in_full));
    }

    #[gpui::test]
    fn the_full_player_opens_as_it_was_left_and_keeps_the_browsing_session(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(800.)));
        cx.simulate_accessibility_activation();
        let (state, player) = shell.read_with(cx, |s, _| (s.state.clone(), s.player.clone()));
        state.update(cx, |s, cx| {
            s.enqueue(Track::from_catalog(&song("layout-fixture")).unwrap(), false);
            cx.notify();
        });
        cx.run_until_parked();
        player.update(cx, |p, cx| {
            p.accept(1, crate::player::Progress::at("paused", 10.), cx);
        });
        cx.run_until_parked();
        shell.update_in(cx, |s, _, cx| s.toggle_panel(Panel::UpNext, cx));
        let (route, queue) = state.read_with(cx, |s, _| (s.route.clone(), s.queue()));
        let pressed = |cx: &mut VisualTestContext, id: &str| {
            cx.run_until_parked();
            let tree: serde_json::Value = serde_json::from_str(
                &cx.update(|window, _| window.debug_a11y_tree_json().unwrap()),
            )
            .unwrap();
            tree["nodes"].as_object().unwrap().values().any(|node| {
                node["element_id"]
                    .as_str()
                    .is_some_and(|key| key.contains(id))
                    && node["aria"]["toggled"] == "True"
            })
        };

        let toggle = |pane: Panel, cx: &mut VisualTestContext| {
            shell.update_in(cx, |s, _, cx| s.toggle_panel(pane, cx));
            cx.run_until_parked();
        };
        // It opens with the words until it is left another way.
        shell.update_in(cx, |s, w, cx| s.enter_full(w, cx));
        assert!(shell.read_with(cx, |s, _| s.full_open));
        assert!(pressed(cx, "full-lyrics"));
        toggle(Panel::Lyrics, cx);
        assert!(!pressed(cx, "full-lyrics") && !pressed(cx, "full-queue"));

        // The painted layout, not a model of its coordinates. The synthetic cover has the
        // default square aspect.
        let mut pre_breakpoint = None;
        for (w, h) in [(552., 560.), (859., 1200.), (860., 1200.), (1280., 800.)] {
            cx.simulate_resize(gpui::size(px(w), px(h)));
            cx.run_until_parked();
            let cover = cx.debug_bounds("full-cover").expect("artwork is visible");
            let controls = cx.debug_bounds("full-transport-column").expect("transport");
            assert!(cx.debug_bounds("full-listening-pane").is_none());
            assert_eq!(cover.size.width, cover.size.height);
            assert!((cover.center().x - px(w / 2.)).abs() <= px(1.));
            assert!((controls.center().x - cover.center().x).abs() <= px(1.));
            assert!(cover.top() >= px(55.) && cover.left() >= px(-1.));
            assert!(cover.bottom() < controls.top());
            assert!(controls.bottom() <= px(h - 28.));
            if w == 859. {
                pre_breakpoint = Some((cover.size.width, controls.top()));
            } else if w == 860. {
                let (old_width, old_y) = pre_breakpoint.unwrap();
                assert!((cover.size.width - old_width).abs() <= px(1.));
                assert_eq!(controls.top(), old_y);
            }
        }

        toggle(Panel::Lyrics, cx);
        assert!(pressed(cx, "full-lyrics"));
        let cover = cx.debug_bounds("full-cover").expect("side-by-side cover");
        let pane = cx.debug_bounds("full-listening-pane").expect("lyrics pane");
        assert!(cover.right() < pane.left());
        assert!((cover.center().x - px(320.)).abs() <= px(1.));
        state.update(cx, |s, cx| {
            s.lyrics.video_id = s.current_track().map(|track| track.video_id.clone());
            s.lyrics.words = goosic_gpui::state::Words::Missing;
            cx.notify();
        });
        assert!(
            !pressed(cx, "full-lyrics"),
            "a missing lyric leaves the cover visible"
        );
        assert!(cx.debug_bounds("full-listening-pane").is_none());
        let cover = cx
            .debug_bounds("full-cover")
            .expect("missing lyrics leave artwork");
        assert!((cover.center().x - px(640.)).abs() <= px(1.));
        state.update(cx, |s, cx| {
            s.lyrics.words = goosic_gpui::state::Words::Loading;
            cx.notify();
        });
        assert!(!pressed(cx, "full-lyrics"), "it opens for words alone");
        state.update(cx, |s, cx| {
            // Another song's: what they lacked says nothing about this one.
            s.lyrics.video_id = Some("another".into());
            s.lyrics.words = goosic_gpui::state::Words::Missing;
            cx.notify();
        });
        // With no service here that lookup fails, which the pane says.
        assert!(pressed(cx, "full-lyrics"), "it looks for this song's own");
        state.update(cx, |s, cx| {
            s.lyrics.words = goosic_gpui::state::Words::Missing;
            cx.notify();
        });
        assert!(!pressed(cx, "full-lyrics"));
        toggle(Panel::Lyrics, cx);
        assert!(pressed(cx, "full-lyrics"), "asked for by hand, it opens");
        shell.update_in(cx, |s, w, cx| {
            s.leave_full(w, cx);
            assert_eq!(s.panel, Some(Panel::UpNext));
            s.enter_full(w, cx);
        });
        assert!(pressed(cx, "full-lyrics"));

        // A pane chosen by hand is there on reopening, and in the next session.
        shell.update_in(cx, |s, w, cx| {
            s.toggle_panel(Panel::UpNext, cx);
            s.leave_full(w, cx);
            s.enter_full(w, cx);
        });
        assert!(pressed(cx, "full-queue"));
        cx.update(|_, cx| {
            assert_eq!(
                crate::preferences::Preferences::get(cx).full_player_pane,
                crate::full_player::FullPane::UpNext
            )
        });
        shell.read_with(cx, |s, cx| {
            assert_eq!(s.state, state);
            assert_eq!(s.player, player);
            assert_eq!(s.state.read(cx).route, route);
            assert_eq!(s.state.read(cx).queue(), queue);
            assert_eq!(s.player.read(cx).position(), 10.);
        });
    }

    #[gpui::test]
    fn full_player_panes_expose_their_pressed_state(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(1100.)));
        play(&shell, cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.enter_full(window, cx);
            shell
                .full
                .update(cx, |full, cx| full.toggle(Panel::UpNext, cx));
        });
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        for (id, pressed) in [("full-lyrics", "False"), ("full-queue", "True")] {
            assert!(
                tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["element_id"]
                        .as_str()
                        .is_some_and(|element| element.contains(id))
                        && node["aria"]["toggled"] == pressed
                }),
                "{id} must report its pressed state"
            );
        }
    }

    #[gpui::test]
    fn what_is_closed_is_seen_leaving_and_is_out_of_the_way(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.update(|_, cx| {
            let mut theme = cx.global::<Theme>().clone();
            theme.reduce_motion = false;
            cx.set_global(theme);
        });
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(Ask::Delete("PL1".into(), "Mix".into()), window, cx);
            shell.dialog.clone().unwrap().update(cx, |dialog, cx| {
                // Closed twice before it has gone, it must not take the next one with it.
                dialog.close(window, cx);
                dialog.close(window, cx);
            });
        });
        shell.update_in(cx, |shell, window, cx| {
            assert!(shell.dialog.is_none());
            assert_eq!(shell.leaving.len(), 1);
            shell.open_quick(window, cx);
            assert!(shell.quick.is_some(), "what leaves is in the way");
            shell.finish_quick(None, window, cx);
            assert_eq!(shell.leaving.len(), 2);
            shell.open_dialog(Ask::Delete("PL2".into(), "Mix".into()), window, cx);
        });
        cx.executor().advance_clock(Motion::Fold.settles());
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| {
            assert!(shell.leaving.is_empty(), "what has left is let go of");
            assert!(shell.dialog.is_some());
        });
    }

    /// As a listener does it, from within what is open, and with everything moving.
    #[gpui::test]
    fn what_is_open_closes_from_within_by_key_and_by_click(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        cx.update(|_, cx| cx.global_mut::<Theme>().reduce_motion = false);
        let quick = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
            shell.update_in(cx, |shell, window, cx| shell.open_quick(window, cx));
            cx.run_until_parked();
            assert!(shell.read_with(cx, |shell, _| shell.quick.is_some()));
        };
        cx.simulate_accessibility_activation();
        let closed = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let heard = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
            assert!(!heard.contains("Quick Search") && !heard.contains("brought back"));
            shell.read_with(cx, |shell, _| {
                assert!(shell.quick.is_none() && shell.dialog.is_none());
                assert_eq!(shell.leaving.len(), 1, "it is seen leaving");
            });
            cx.executor().advance_clock(Motion::Fold.settles());
            cx.run_until_parked();
            assert!(shell.read_with(cx, |shell, _| shell.leaving.is_empty()));
        };
        for keys in ["escape", "enter", "secondary-k"] {
            quick(&shell, cx);
            cx.simulate_keystrokes(keys);
            closed(&shell, cx);
        }
        quick(&shell, cx);
        let row = cx
            .debug_bounds("quick-selected")
            .expect("it offers something");
        cx.simulate_click(row.center(), gpui::Modifiers::default());
        closed(&shell, cx);
        for by_key in [true, false] {
            shell.update_in(cx, |shell, window, cx| {
                shell.open_dialog(Ask::Delete("PL1".into(), "Mix".into()), window, cx)
            });
            cx.run_until_parked();
            if by_key {
                cx.simulate_keystrokes("escape");
            } else {
                let cancel = cx.debug_bounds("dialog-cancel").expect("it can be left");
                cx.simulate_click(cancel.center(), gpui::Modifiers::default());
            }
            closed(&shell, cx);
        }
    }

    #[gpui::test]
    fn an_open_question_keeps_the_keyboard(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(Ask::Delete("PL1".into(), "Mix".into()), window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        assert!(!hears(&shell, cx), "the page behind it heard a key");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.dialog.is_none()));
        assert!(hears(&shell, cx));
    }

    #[gpui::test]
    fn keyboard_dialog_restores_the_settings_opener_or_falls_back_after_its_removal(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(1100.)));
        shell.update_in(cx, |shell, window, cx| {
            shell.press(Shortcut::Settings, window, cx)
        });
        cx.run_until_parked();
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let mut opener = None;
        // Find the actual Settings button by keyboard navigation and the rendered AX name.
        for _ in 0..128 {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            let Some(focus) = tree["gpui_focus"].as_str() else {
                continue;
            };
            if tree["nodes"][focus]["aria"]["label"] == "View Changelog" {
                opener = focused(cx);
                break;
            }
        }
        let opener = opener.expect("the Changelog button is reachable by Tab");
        let open_changelog = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("enter");
            cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse("enter").unwrap(),
            });
            cx.run_until_parked();
            assert!(shell.read_with(cx, |shell, _| shell.dialog.is_some()));
        };
        open_changelog(cx);
        assert_ne!(focused(cx).as_ref(), Some(&opener));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(focused(cx), Some(opener.clone()));
        assert!(shell.read_with(cx, |shell, _| shell.dialog.is_none()));

        // The originating button is gone if a different page replaces Settings while the modal
        // is open. Closing must choose the visible shell root, not a detached focus handle.
        open_changelog(cx);
        turn_to(&shell, "second", &[], cx);
        cx.run_until_parked();
        assert!(!cx.update(|window, _| opener.is_rendered(window)));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.dialog.is_none()));
        assert_eq!(
            focused(cx),
            Some(shell.read_with(cx, |shell, _| shell.focus.clone()))
        );
        assert!(hears(&shell, cx));
    }

    #[gpui::test]
    fn dialog_opener_is_the_menu_trigger_and_not_its_disappearing_keyboard_handle(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        let opener = stops(cx).pop().unwrap();
        cx.update(|window, cx| window.focus(&opener, cx));
        shell.update_in(cx, |shell, window, cx| {
            shell.choose(
                Choice::Menu(Kind::Player, gpui::point(px(100.), px(100.)).into(), false),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        assert_ne!(focused(cx).as_ref(), Some(&opener));
        // Menu action callbacks open the dialog before the menu's dismissal callback runs.
        // Verify the capture is its real underlying trigger, rather than the temporary menu.
        assert_eq!(
            cx.update(|window, cx| shell
                .read(cx)
                .menus
                .read(cx)
                .focus_before_dialog(window, cx)),
            Some(opener)
        );
    }

    #[gpui::test]
    fn closing_dialog_after_a_face_change_uses_the_visible_full_player(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        // Keep a real current entry in the synthetic queue: opening Search notifies ShellState,
        // and Session::state_changed would otherwise clear a track shown only by play().
        let (state, player) =
            shell.read_with(cx, |shell, _| (shell.state.clone(), shell.player.clone()));
        state.update(cx, |state, cx| {
            state.enqueue(Track::from_catalog(&song("face-fixture")).unwrap(), false);
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(
            state.read_with(cx, |state, _| state
                .current_track()
                .unwrap()
                .video_id
                .clone()),
            "face-fixture"
        );
        player.update(cx, |player, cx| {
            player.accept(1, crate::player::Progress::at("paused", 10.), cx);
        });
        cx.run_until_parked();
        shell.update_in(cx, |shell, window, cx| shell.open_search(window, cx));
        cx.run_until_parked();
        assert_eq!(
            player.read_with(cx, |player, _| player
                .song
                .as_ref()
                .unwrap()
                .video_id
                .clone()),
            "face-fixture"
        );
        assert_eq!(player.read_with(cx, |player, _| player.position()), 10.);
        assert!(cx.update(|window, cx| shell.read(cx).search.read(cx).is_typing(window, cx)));
        let search = focused(cx).unwrap();
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(Ask::Delete("PLfixture".into(), "Mix".into()), window, cx)
        });
        cx.run_until_parked();
        // Another shell event changed the face while the question was open.
        shell.update_in(cx, |shell, window, cx| {
            shell.enter_full(window, cx);
            let dialog = shell.dialog.clone().unwrap();
            dialog.update(cx, |dialog, cx| dialog.take_focus(window, cx));
        });
        cx.run_until_parked();
        assert!(
            shell.read_with(cx, |shell, _| shell.full_open),
            "the synthetic track permits the face change"
        );
        assert!(
            cx.update(|window, cx| shell
                .read(cx)
                .dialog
                .as_ref()
                .unwrap()
                .read(cx)
                .contains_focus(window, cx)),
            "the dialog owns the keyboard before Escape"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            shell.read_with(cx, |shell, _| shell.dialog.is_none()),
            "Escape closed the dialog"
        );
        assert!(
            shell.read_with(cx, |shell, _| shell.full_open),
            "the full player stayed open"
        );
        assert_ne!(focused(cx), Some(search));
        assert!(cx.update(|window, cx| shell.read(cx).full.read(cx).is_focused(window)));
    }

    #[gpui::test]
    fn modal_name_field_receives_typing_without_window_shortcuts(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(
                Ask::Rename("PLfixture".into(), "Old name".into()),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        let expanded = shell.read_with(cx, |shell, _| shell.expanded);
        // Paste/selection are handled by the field and ordinary characters by the input method.
        cx.simulate_keystrokes("secondary-a n e w space n a m e");
        cx.run_until_parked();
        cx.simulate_accessibility_activation();
        let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(
            tree["nodes"].as_object().unwrap().values().any(|node| {
                let aria = &node["aria"];
                aria["role"] == "TextInput"
                    && aria["label"] == "Name"
                    && aria["value"] == "new name"
            }),
            "{json}"
        );
        // Also imitate the native menu-bar's already-dispatched shortcut.
        shell.update_in(cx, |shell, window, cx| {
            shell.press(Shortcut::Sidebar, window, cx)
        });
        assert_eq!(shell.read_with(cx, |shell, _| shell.expanded), expanded);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.dialog.is_none()));
    }

    #[gpui::test]
    fn whats_new_keeps_its_buttons_in_the_smallest_window(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(552.), px(560.)));
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(Ask::WhatsNew, window, cx)
        });
        cx.run_until_parked();
        for (w, h) in [(552., 560.), (1280., 800.)] {
            cx.simulate_resize(gpui::size(px(w), px(h)));
            cx.run_until_parked();
            let card = cx.debug_bounds("whats-new").expect("What's New");
            let buttons = cx.debug_bounds("whats-new-buttons").expect("its buttons");
            assert!(card.top() >= px(0.) && card.bottom() <= px(h), "{card:?}");
            assert!(card.left() >= px(0.) && card.right() <= px(w), "{card:?}");
            assert!(buttons.bottom() <= card.bottom(), "{buttons:?} in {card:?}");
        }
    }

    #[gpui::test]
    fn tab_and_reverse_tab_cannot_leave_a_modal(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        for ask in [
            Ask::Rename("PLfixture".into(), "Mix".into()),
            Ask::Delete("PLfixture".into(), "Mix".into()),
            Ask::WhatsNew,
        ] {
            shell.update_in(cx, |shell, window, cx| shell.open_dialog(ask, window, cx));
            cx.run_until_parked();
            let inside = |cx: &mut VisualTestContext| {
                let dialog = shell
                    .read_with(cx, |shell, _| shell.dialog.clone())
                    .expect("dialog stays open");
                cx.update(|window, cx| dialog.read(cx).contains_focus(window, cx))
            };
            assert!(inside(cx));
            let mut visited = Vec::new();
            for key in ["tab", "shift-tab"] {
                for _ in 0..8 {
                    cx.simulate_keystrokes(key);
                    cx.run_until_parked();
                    assert!(inside(cx), "focus left the modal on {key}");
                    let at = focused(cx);
                    if !visited.contains(&at) {
                        visited.push(at);
                    }
                }
            }
            assert!(
                visited.len() >= 2,
                "keyboard must still reach the modal's controls"
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(shell.read_with(cx, |shell, _| shell.dialog.is_none()));
        }
    }

    fn asked(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Ask> {
        shell.read_with(cx, |shell, cx| {
            let dialog = shell.dialog.as_ref()?;
            Some(dialog.read(cx).ask().clone())
        })
    }

    fn come_back(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        shell.update_in(cx, |shell, window, cx| shell.greet(window, cx));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn an_announcement_is_shown_once_and_never_over_something_else(cx: &mut TestAppContext) {
        use goosic_shell_support::announcements::{Announcement, Audience, Board};

        let (shell, cx) = open(cx);
        pretend::TODAY.set(Some(Day {
            year: 2027,
            month: 3,
            day: 1,
        }));
        let news = |id: &str| Announcement {
            id: id.into(),
            title: "Fixture news".into(),
            message: "Words".into(),
            link: None,
            starts: None,
            ends: "2027-03-31".into(),
            audience: Audience::default(),
        };
        let publish = |cx: &mut VisualTestContext, sequence, id: &str| {
            let board = Board {
                sequence,
                announcements: vec![news(id)],
                switches: Vec::new(),
            };
            cx.update(|_, cx| crate::announcements::Notices::take(Some(board), cx));
        };

        let ask = Ask::Rename("PLfixture".into(), "Mix".into());
        shell.update_in(cx, |shell, window, cx| shell.open_dialog(ask, window, cx));
        publish(cx, 2, "first");
        come_back(&shell, cx);
        assert!(matches!(asked(&shell, cx), Some(Ask::Rename(..))));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(matches!(asked(&shell, cx), Some(Ask::Announcement(..))));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        come_back(&shell, cx);
        assert!(asked(&shell, cx).is_none());

        // An older file is not taken back.
        publish(cx, 1, "older");
        come_back(&shell, cx);
        assert!(asked(&shell, cx).is_none());

        // Turned off, nothing is shown.
        cx.update(|_, cx| {
            crate::preferences::Preferences::change(cx, |kept| kept.announcements = false)
        });
        publish(cx, 3, "second");
        come_back(&shell, cx);
        assert!(asked(&shell, cx).is_none());
    }

    #[gpui::test]
    fn christmas_is_wished_once_a_year_and_never_over_something_else(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let on = |year, month, day| pretend::TODAY.set(Some(Day { year, month, day }));

        on(2026, 12, 23);
        come_back(&shell, cx);
        assert!(asked(&shell, cx).is_none());

        // It waits for what is open, and comes once that is closed.
        on(2026, 12, 25);
        let ask = Ask::Rename("PLfixture".into(), "Mix".into());
        shell.update_in(cx, |shell, window, cx| shell.open_dialog(ask, window, cx));
        come_back(&shell, cx);
        assert!(matches!(asked(&shell, cx), Some(Ask::Rename(..))));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(matches!(asked(&shell, cx), Some(Ask::Christmas)));

        // Return ends it as Escape does, and it does not come again until the next year.
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(asked(&shell, cx).is_none());
        come_back(&shell, cx);
        assert!(asked(&shell, cx).is_none());
        on(2027, 12, 24);
        come_back(&shell, cx);
        assert!(matches!(asked(&shell, cx), Some(Ask::Christmas)));

        // On purpose, it opens on any day.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        on(2028, 6, 1);
        shell.update_in(cx, |shell, window, cx| {
            shell.choose(Choice::Ask(Ask::Christmas), window, cx)
        });
        cx.run_until_parked();
        assert!(matches!(asked(&shell, cx), Some(Ask::Christmas)));
        pretend::TODAY.set(None);
    }

    #[gpui::test]
    fn the_changelog_shows_the_greeting_and_comes_back(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let day = Day {
            year: 2026,
            month: 12,
            day: 25,
        };
        pretend::TODAY.set(Some(day));
        cx.simulate_resize(gpui::size(px(1280.), px(816.)));
        // The notes of the release that brought it, whatever is newest by now.
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(Ask::Changelog, window, cx);
            let dialog = shell.dialog.clone().unwrap();
            dialog.update(cx, |dialog, cx| dialog.read_release("0.5.0-beta.4", cx));
        });
        cx.run_until_parked();
        // Tab goes from the versions to the notes, to their button, and round to the filter.
        cx.simulate_keystrokes("tab");
        let reader = focused(cx);
        cx.simulate_keystrokes("tab");
        let button = focused(cx);
        assert_ne!(button, reader);
        cx.simulate_keystrokes("tab");
        assert!(focused(cx) != button && focused(cx) != reader);
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(focused(cx), button);
        cx.simulate_keystrokes("shift-tab");
        assert_eq!(focused(cx), reader);
        let at = cx.debug_bounds("notes-greeting").unwrap().center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(matches!(asked(&shell, cx), Some(Ask::Christmas)));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(matches!(asked(&shell, cx), Some(Ask::Changelog)));
        assert!(!shell.read_with(cx, |shell, _| shell.covered));
        assert_eq!(focused(cx), reader, "reading goes on where it was");
        assert!(cx.debug_bounds("notes-greeting").is_some());
        // It was seen, so closing the notes does not bring it up a second time.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(asked(&shell, cx).is_none());
        pretend::TODAY.set(None);
    }

    #[gpui::test]
    fn the_greeting_covers_the_page_and_gives_it_back(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(Ask::Christmas, window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.covered));
        // Its one button is what Tab finds, whichever way and however often.
        for key in ["tab", "tab", "shift-tab"] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            let dialog = shell
                .read_with(cx, |shell, _| shell.dialog.clone())
                .unwrap();
            assert!(cx.update(|window, cx| dialog.read(cx).contains_focus(window, cx)));
        }
        // A button acts as the key is let go.
        cx.simulate_keystrokes("enter");
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyUpEvent { keystroke });
        cx.run_until_parked();
        assert!(!shell.read_with(cx, |shell, _| shell.covered));
        let focused = cx.update(|window, cx| shell.read(cx).focus.is_focused(window));
        assert!(focused, "the keyboard goes back to the window");
    }

    #[gpui::test]
    fn return_deletes_nothing_once_the_question_was_handed_the_keyboard(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let asks = [
            Ask::Delete("PL1".into(), "Mix".into()),
            Ask::SignOut("1".into(), "Someone".into()),
        ];
        for ask in asks {
            for handed_back in [false, true] {
                let ask = ask.clone();
                shell.update_in(cx, |shell, window, cx| shell.open_dialog(ask, window, cx));
                cx.run_until_parked();
                if handed_back {
                    cx.update(|window, cx| window.blur(cx));
                    cx.run_until_parked();
                }
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
                let asking = shell.read_with(cx, |shell, _| shell.dialog.is_some());
                assert_eq!(asking, handed_back);
            }
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(shell.read_with(cx, |shell, _| shell.dialog.is_none()));
        }
    }

    #[gpui::test]
    fn a_menu_opened_over_another_has_the_keyboard(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            let at = gpui::point(px(100.), px(100.));
            shell.choose(Choice::Menu(Kind::Account, at.into(), false), window, cx)
        });
        cx.run_until_parked();
        let menu = focused(cx);
        cx.simulate_keystrokes("escape");
        let right = |at, cx: &mut VisualTestContext| {
            cx.simulate_mouse_down(at, gpui::MouseButton::Right, Default::default());
            cx.simulate_mouse_up(at, gpui::MouseButton::Right, Default::default());
            cx.run_until_parked();
        };
        // Down the middle of the page, where the songs' own menus are.
        let view = cx.update(|window, _| window.viewport_size());
        let mut songs = Vec::new();
        for y in (60..f32::from(view.height) as i32 - 120).step_by(12) {
            let at = gpui::point(view.width / 2., px(y as f32));
            right(at, cx);
            if focused(cx) == menu {
                songs.push(at);
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
            }
        }
        // The lower first: its menu opens downwards and leaves the upper song in reach.
        let (upper, lower) = (songs[0], *songs.last().unwrap());
        assert_ne!(upper, lower);
        right(lower, cx);
        assert_eq!(focused(cx), menu);
        right(upper, cx);
        assert_eq!(focused(cx), menu, "the second menu hears no key");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_ne!(focused(cx), menu);
    }

    #[gpui::test]
    fn the_volume_keys_leave_the_keyboard_on_a_song(cx: &mut TestAppContext) {
        let (_shell, cx) = open(cx);
        let mut songs = 0;
        for stop in stops(cx) {
            cx.update(|window, cx| window.focus(&stop, cx));
            cx.run_until_parked();
            if !cx.update(|window, _| song_has_focus(window)) {
                continue;
            }
            songs += 1;
            cx.simulate_keystrokes("secondary-up secondary-down");
            assert_eq!(focused(cx).as_ref(), Some(&stop));
            cx.simulate_keystrokes("down");
            assert_ne!(focused(cx), Some(stop));
        }
        assert_eq!(songs, 2);
    }

    #[gpui::test]
    fn queue_find_keeps_volume_shortcuts_out_of_both_main_player_faces(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(800.)));
        let (state, player) = shell.read_with(cx, |s, _| (s.state.clone(), s.player.clone()));
        state.update(cx, |state, cx| {
            state.enqueue(Track::from_catalog(&song("queue-fixture")).unwrap(), false);
            cx.notify();
        });
        cx.run_until_parked();
        player.update(cx, |player, cx| {
            player.accept(1, crate::player::Progress::at("paused", 10.), cx);
            player.set_volume_position(0.5, cx);
        });
        cx.run_until_parked();

        for full in [false, true] {
            let queue = shell.update_in(cx, |shell, window, cx| {
                if full {
                    shell.enter_full(window, cx);
                    if shell.full.read(cx).open_queue().is_none() {
                        shell.toggle_panel(Panel::UpNext, cx);
                    }
                    shell.full.read(cx).open_queue().unwrap()
                } else {
                    shell.toggle_panel(Panel::UpNext, cx);
                    shell.queue.clone()
                }
            });
            cx.run_until_parked();
            let key = gpui::Keystroke {
                key_char: Some("q".into()),
                ..gpui::Keystroke::parse("q").unwrap()
            };
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: key,
                is_held: false,
                prefer_character_input: false,
            });
            cx.run_until_parked();
            assert!(cx.update(|window, cx| queue.read(cx).typing(window, cx)));
            let before = player.read_with(cx, |player, _| player.volume_position());
            cx.simulate_keystrokes("secondary-up");
            cx.run_until_parked();
            assert_eq!(
                player.read_with(cx, |player, _| player.volume_position()),
                before
            );
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(!cx.update(|window, cx| queue.read(cx).typing(window, cx)));
            assert_eq!(shell.read_with(cx, |shell, _| shell.full_open), full);
            cx.simulate_keystrokes("secondary-up");
            cx.run_until_parked();
            assert!(player.read_with(cx, |player, _| player.volume_position()) > before);
        }
    }

    #[gpui::test]
    fn a_page_replaced_behind_another_window_leaves_this_one_its_keys(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let song = stops(cx).into_iter().find(|stop| {
            cx.update(|window, cx| window.focus(stop, cx));
            cx.run_until_parked();
            cx.update(|window, _| song_has_focus(window))
        });
        assert_eq!(focused(cx), song);
        cx.deactivate_window();
        turn_to(&shell, "second", &[], cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert!(hears(&shell, cx));
    }

    /// Chooses Full-Screen Player, the last thing in the player's More.
    fn full_player_from_more(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
        shell.update_in(cx, |shell, window, cx| {
            let at = gpui::point(px(100.), px(100.));
            shell.choose(Choice::Menu(Kind::Player, at.into(), false), window, cx)
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("up enter");
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_menu_leaves_the_keyboard_where_its_choice_put_it(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        play(&shell, cx);
        let button = stops(cx).pop().unwrap();
        cx.update(|window, cx| window.focus(&button, cx));
        full_player_from_more(&shell, cx);
        shell.update_in(cx, |shell, window, cx| {
            assert!(shell.full_open);
            assert!(shell.full.read(cx).is_focused(window), "under the player");
        });
        full_player_from_more(&shell, cx);
        shell.update_in(cx, |shell, window, _| {
            assert!(!shell.full_open);
            assert!(shell.focus.is_focused(window), "in the player that left");
        });

        // Closed without a choice, it gives the keyboard back.
        cx.update(|window, cx| window.focus(&button, cx));
        shell.update_in(cx, |shell, window, cx| {
            let at = gpui::point(px(100.), px(100.));
            shell.choose(Choice::Menu(Kind::Player, at.into(), false), window, cx)
        });
        cx.run_until_parked();
        assert_ne!(focused(cx).as_ref(), Some(&button));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(focused(cx), Some(button));
    }

    #[gpui::test]
    fn search_has_the_keyboard_wherever_it_is_opened_from(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        for full in [false, true] {
            turn_to(&shell, "first", &["one", "two"], cx);
            play(&shell, cx);
            shell.update_in(cx, |shell, window, cx| {
                if full {
                    shell.enter_full(window, cx);
                } else {
                    window.focus_next(cx);
                }
            });
            cx.run_until_parked();
            assert_eq!(shell.read_with(cx, |shell, _| shell.full_open), full);
            shell.update_in(cx, |shell, window, cx| {
                shell.press(Shortcut::Search, window, cx)
            });
            cx.run_until_parked();
            shell.update_in(cx, |shell, window, cx| {
                assert!(shell.search.read(cx).is_typing(window, cx), "full: {full}");
            });
        }
    }

    #[gpui::test]
    fn quick_actions_opens_from_search_and_returns_focus_on_escape(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.press(Shortcut::Search, window, cx)
        });
        cx.run_until_parked();
        let before = focused(cx);
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.quick.is_some()));
        assert_ne!(focused(cx), before);
        cx.simulate_accessibility_activation();
        let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
        assert!(json.contains("Quick Search"));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.quick.is_none()));
        assert_eq!(focused(cx), before);
    }

    #[gpui::test]
    fn quick_search_results_resize_between_the_field_and_footer(cx: &mut TestAppContext) {
        let (_shell, cx) = open(cx);
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        for (height, desktop) in [(800., true), (320., false), (800., true)] {
            cx.simulate_resize(gpui::size(px(900.), px(height)));
            cx.run_until_parked();
            let card = cx
                .debug_bounds("quick-actions-card")
                .expect("open Quick Search");
            let list = cx.debug_bounds("quick-action-results").expect("match list");
            let footer = cx
                .debug_bounds("quick-action-footer")
                .expect("selection status");
            assert!(list.size.height > px(0.));
            assert!(list.bottom() <= footer.top());
            assert!(footer.bottom() <= card.bottom());
            assert!(card.bottom() <= px(height) - Space::L);
            if desktop {
                assert_eq!(list.size.height, px(420.));
            } else {
                assert!(list.size.height < px(420.));
                // A full list uses the room left by the measured field and footer.
                assert!(card.bottom() >= px(height) - Space::L - px(1.));
            }
        }
    }

    fn quick_action_status(cx: &mut VisualTestContext) -> String {
        cx.update(|window, _| {
            let tree: serde_json::Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            let mut nodes = tree["nodes"].as_object().unwrap().values().filter(|node| {
                node["element_id"]
                    .as_str()
                    .is_some_and(|id| id.contains("quick-action-selection-status"))
            });
            let status = nodes.next().expect("the real palette live-status node");
            assert!(
                nodes.next().is_none(),
                "one status, not an extra synthetic duplicate"
            );
            assert_eq!(status["aria"]["role"], "Status");
            assert_ne!(status["synthetic"], true);
            assert!(!status["aria"]["on_action"]
                .as_array()
                .is_some_and(|actions| {
                    actions
                        .iter()
                        .any(|action| action == "Focus" || action == "Click")
                }));
            let focus = tree["gpui_focus"]
                .as_str()
                .expect("the palette field has focus");
            assert_eq!(tree["nodes"][focus]["aria"]["label"], "Quick Search");
            assert!(
                tree["active_descendant_focus"].is_null(),
                "do not report a sibling as focused"
            );
            status["aria"]["label"].as_str().unwrap().to_owned()
        })
    }

    fn release_a11y_nodes(cx: &mut VisualTestContext) -> Vec<(String, accesskit::NodeId)> {
        cx.update(|window, _| {
            let tree: serde_json::Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter_map(|node| {
                    let label = node["aria"]["label"].as_str()?;
                    let id = node["accesskit_id"].as_str()?.parse().ok()?;
                    Some((label.to_owned(), accesskit::NodeId(id)))
                })
                .collect()
        })
    }

    fn release_a11y_click(cx: &mut VisualTestContext, id: accesskit::NodeId) {
        cx.simulate_accessibility_action(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: id,
            data: None,
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn stale_accessible_quick_action_does_not_run_its_replacement(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_keystrokes("secondary-k");
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let search = release_a11y_nodes(cx)
            .into_iter()
            .find(|(s, _)| s == "Search music")
            .unwrap()
            .1;
        cx.simulate_keystrokes("u p space n e x t");
        cx.run_until_parked();
        release_a11y_click(cx, search);
        assert!(
            shell.read_with(cx, |s, _| s.quick.is_some()),
            "stale Search activated a different action"
        );
        let next = release_a11y_nodes(cx)
            .into_iter()
            .find(|(s, _)| s == "Toggle Up Next")
            .unwrap()
            .1;
        release_a11y_click(cx, next);
        assert!(shell.read_with(cx, |s, _| s.quick.is_none()
            && s.panel == Some(Panel::UpNext)));
    }

    #[gpui::test]
    fn stale_accessible_release_cannot_select_a_different_edition(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.open_dialog(Ask::Changelog, window, cx)
        });
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let get = |cx: &mut VisualTestContext, label: &str| {
            release_a11y_nodes(cx)
                .into_iter()
                .find(|(s, _)| s == label)
                .unwrap_or_else(|| panic!("missing {label}"))
                .1
        };
        let stable = get(cx, "Stable");
        release_a11y_click(cx, stable);
        let stables: Vec<_> = release_a11y_nodes(cx)
            .into_iter()
            .filter(|(s, _)| s.ends_with(" · Stable"))
            .collect();
        assert!(!stables.is_empty());
        let experimental = get(cx, "Experimental");
        release_a11y_click(cx, experimental);
        let trials: Vec<_> = release_a11y_nodes(cx)
            .into_iter()
            .filter(|(s, _)| s.ends_with(" · Experimental"))
            .collect();
        assert!(!trials.is_empty());
        assert!(
            stables
                .iter()
                .all(|(_, old)| !trials.iter().any(|(_, new)| old == new)),
            "filtered release nodes must not be reused for a different version"
        );
        release_a11y_click(cx, stables[0].1);
        assert_eq!(
            trials.len(),
            release_a11y_nodes(cx)
                .iter()
                .filter(|(s, _)| s.ends_with(" · Experimental"))
                .count()
        );
        // The same release must retain its identity when both channels are shown.
        let all = get(cx, "All");
        release_a11y_click(cx, all);
        for (name, id) in trials {
            assert_eq!(get(cx, &name), id);
        }
    }

    #[gpui::test]
    fn quick_actions_status_tracks_keyboard_selection_without_moving_field_focus(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.press(Shortcut::Search, window, cx)
        });
        cx.run_until_parked();
        let before = focused(cx);
        let state = shell.read_with(cx, |s, _| s.state.clone());
        let original = state.read_with(cx, |s, _| (s.route.clone(), s.queue()));
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let field = focused(cx);
        assert_ne!(field, before);
        assert_eq!(quick_action_status(cx), "Selected: Search music");
        for (key, label) in [
            ("down", "Selected: Toggle Up Next"),
            ("tab", "Selected: Toggle Lyrics"),
            ("shift-tab", "Selected: Toggle Up Next"),
        ] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            assert_eq!(quick_action_status(cx), label);
            assert_eq!(focused(cx), field);
        }
        // An unrelated notified state redraw does not manufacture a new message.
        state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(quick_action_status(cx), "Selected: Toggle Up Next");
        assert_eq!(focused(cx), field);
        cx.simulate_keystrokes("u p space n e x t");
        cx.run_until_parked();
        assert_eq!(quick_action_status(cx), "Selected: Toggle Up Next");
        cx.simulate_keystrokes("z");
        cx.run_until_parked();
        assert_eq!(quick_action_status(cx), "Selected: Search for “up nextz”");
        assert_eq!(
            state.read_with(cx, |s, _| (s.route.clone(), s.queue())),
            original
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(focused(cx), before);
        assert!(shell.read_with(cx, |s, _| s.quick.is_none()));

        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_keystrokes("u p space n e x t");
        cx.run_until_parked();
        assert_eq!(quick_action_status(cx), "Selected: Toggle Up Next");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |s, _| s.quick.is_none()
            && s.panel == Some(Panel::UpNext)));
    }

    #[gpui::test]
    fn quick_actions_keyboard_runs_only_the_selected_available_action(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_keystrokes("u p space n e x t enter");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.quick.is_none()));
        assert_eq!(
            shell.read_with(cx, |shell, _| shell.panel),
            Some(Panel::UpNext)
        );

        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_keystrokes("n o n s e n s e enter");
        cx.run_until_parked();
        // What names no command is searched for.
        shell.read_with(cx, |shell, cx| {
            assert!(shell.quick.is_none());
            assert_eq!(shell.panel, Some(Panel::UpNext));
            assert_eq!(shell.state.read(cx).search_query(), "nonsense");
        });
    }

    #[gpui::test]
    fn quick_search_finds_songs_the_library_and_any_sleep_timer(cx: &mut TestAppContext) {
        use goosic_gpui::web_host::protocol::OwnPlaylist;
        let (shell, cx) = open(cx);
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let track = |id: &str| {
            let page = CatalogPage {
                tracks: vec![song(id)],
                ..Default::default()
            };
            PageView::from_wire(&page).tracks.remove(0)
        };
        state.update(cx, |state, _| {
            state.play_from_shelf(track("Older"));
            state.play_from_shelf(track("Newer"));
            state.take_orders();
            state.library.playlists = vec![OwnPlaylist {
                id: "PLslow".into(),
                title: "Slow Harbour".into(),
                subtitle: String::new(),
                thumbnail: None,
            }];
        });
        let type_in = |keys: &str, cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("secondary-k");
            cx.simulate_accessibility_activation();
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
        };
        // Empty, it leads with what was played last.
        type_in("", cx);
        assert_eq!(quick_action_status(cx), "Selected: Newer");
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(quick_action_status(cx), "Selected: Older");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            assert_eq!(state.current_track().unwrap().title, "Older");
        });
        type_in("s l", cx);
        assert_eq!(quick_action_status(cx), "Selected: Slow Harbour");
        cx.simulate_keystrokes("escape");
        type_in("s l e e p space 2 5", cx);
        assert_eq!(quick_action_status(cx), "Selected: Sleep in 25 minutes");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, cx| {
            shell.quick.is_none() && shell.player.read(cx).sleep_timer(cx).1
        }));
    }

    #[gpui::test]
    fn quick_actions_finds_the_announced_chord_without_running_a_global_shortcut(
        cx: &mut TestAppContext,
    ) {
        let (shell, cx) = open(cx);
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_accessibility_activation();
        let (query, spoken) = if cfg!(target_os = "macos") {
            (
                "o p t i o n space c o m m a n d space u",
                "Option + Command + U",
            )
        } else {
            ("c o n t r o l space q", "Control + Q")
        };
        cx.simulate_keystrokes(query);
        cx.run_until_parked();
        let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
        assert!(tree.contains("Toggle Up Next"));
        assert!(tree.contains(&format!("Keyboard shortcut: {spoken}")));
        assert!(shell.read_with(cx, |s, _| s.quick.is_some() && s.panel.is_none()));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |s, _| s.quick.is_none()
            && s.panel == Some(Panel::UpNext)));
    }

    #[gpui::test]
    fn quick_actions_local_find_is_discoverable_and_bound_to_the_active_library(
        cx: &mut TestAppContext,
    ) {
        use goosic_gpui::state::Section;
        use goosic_gpui::web_host::protocol::{Engine, Event};
        use goosic_protocol::{AccountSummary, AccountsSnapshot};
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let (typed, spoken) = if cfg!(target_os = "macos") {
            (
                "s h i f t space c o m m a n d space f",
                "Shift + Command + F",
            )
        } else {
            ("c o n t r o l space a l t space f", "Control + Alt + F")
        };
        let tree = |cx: &mut VisualTestContext| {
            cx.update(|window, _| window.debug_a11y_tree_json().unwrap())
        };
        let action = |label: &str, selected: bool, cx: &mut VisualTestContext| {
            let tree: serde_json::Value = serde_json::from_str(&tree(cx)).unwrap();
            tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"] == label
                    && (!selected || node["aria"]["selected"] == true)
            })
        };
        let open_find = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("secondary-k");
            cx.run_until_parked();
            cx.simulate_accessibility_activation();
            cx.simulate_keystrokes(typed);
            cx.run_until_parked();
        };
        // Global Search remains the default, and still responds to "find" where no local field exists.
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_accessibility_activation();
        assert!(action("Search music", true, cx));
        cx.simulate_keystrokes("f i n d");
        cx.run_until_parked();
        assert!(action("Search for “find”", true, cx));
        assert!(action("Search music", false, cx));
        assert!(!action("Find on this page", false, cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        // A collection without a local field must not offer a shortcut that will do nothing.
        open_find(cx);
        assert!(!action("Find on this page", false, cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        let profile = |owner: u128, cx: &mut VisualTestContext| {
            let owner = uuid::Uuid::from_u128(owner).to_string();
            state.update(cx, |s, cx| {
                // Like the Library fixture above, this is only synthetic state; no host is run.
                s.accounts = Some(AccountsSnapshot {
                    epoch: 1,
                    active_account_id: Some(owner.clone()),
                    accounts: vec![AccountSummary {
                        id: owner.clone(),
                        webkit_profile_id: owner,
                        display_name: "Find fixture".into(),
                        email: None,
                        channel: None,
                        avatar_url: None,
                    }],
                });
                s.accounts_failed = false;
                s.hear(Event::Ready {
                    engine: Engine::WKWebView,
                });
                s.route = Place::Library(Section::Albums).key();
                let mut album = song("Evening Water");
                album.kind = CatalogItemKind::Album;
                album.video_id = None;
                let mut albums = vec![album];
                albums.extend((0..70).map(|n| {
                    let title = format!("Fixture album {n}");
                    let mut item = song(&title);
                    item.kind = CatalogItemKind::Album;
                    item.video_id = None;
                    item
                }));
                s.page = Some(PageView::from_wire(&CatalogPage {
                    shelves: vec![CatalogShelf {
                        title: "Albums".into(),
                        id: "fixture".into(),
                        items: albums,
                        layout: ShelfLayout::Cards,
                    }],
                    ..Default::default()
                }));
                s.next_cursor = None;
                cx.notify();
            });
            cx.run_until_parked();
        };
        profile(111, cx);
        let before = state.read_with(cx, |s, _| (s.route.clone(), s.queue()));
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        assert!(action("Search music", true, cx)); // Empty-palette default is unchanged.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        let scroll = shell.read_with(cx, |s, _| s.scroll.clone());
        assert!(scroll.max_offset().y > px(600.));
        cx.update(|window, _| {
            scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y / 2.));
            window.refresh();
        });
        cx.run_until_parked();
        assert!(scroll.offset().y < px(-200.));
        open_find(cx);
        let menu = tree(cx);
        assert!(action("Find on this page", false, cx));
        assert!(menu.contains(&format!("Keyboard shortcut: {spoken}")));
        assert!(!action("Search music", false, cx));
        assert!(shell.read_with(cx, |s, _| s.quick.is_some()));
        assert_eq!(
            state.read_with(cx, |s, _| (s.route.clone(), s.queue())),
            before
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |s, _| s.quick.is_none()));
        let field = shell.read_with(cx, |s, cx| s.library_find.read(cx).focus_handle());
        assert_eq!(focused(cx), Some(field));
        assert_eq!(scroll.offset().y, px(0.)); // Explicit Find reveals the earlier header.
        cx.simulate_keystrokes("w a t e r");
        cx.run_until_parked();
        assert!(tree(cx).contains("1 match"));
        assert_eq!(
            state.read_with(cx, |s, _| (s.route.clone(), s.queue())),
            before
        );

        // A broad textual query initially highlights local Find but also matches another
        // genuine action (Settings' aliases contain "f"). Losing the local view must not
        // silently select that other action on Return. An explicit arrow selection is OK.
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_keystrokes("f");
        cx.run_until_parked();
        assert!(action("Find on this page", false, cx));
        assert!(action("Open Settings", false, cx));
        assert!(action("Find on this page", true, cx));
        profile(222, cx);
        assert!(!action("Find on this page", false, cx));
        assert!(action("Open Settings", false, cx));
        assert_eq!(
            quick_action_status(cx),
            "This view changed. Select an action again."
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |s, _| s.quick.is_some()));
        assert_eq!(
            state.read_with(cx, |s, _| s.route.clone()),
            Place::Library(Section::Albums).key()
        );
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert!(quick_action_status(cx).starts_with("Selected: "));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |s, _| s.quick.is_none()));

        // Reopening on the new owner with the actual word "find" prefers the local
        // filter over global Search, and it becomes inert on yet another switch.
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_keystrokes("f i n d");
        cx.run_until_parked();
        assert!(action("Find on this page", true, cx));
        assert!(action("Search music", false, cx));
        profile(333, cx);
        assert!(action("Search music", false, cx));
        assert!(!action("Search music", true, cx));
        assert_eq!(
            quick_action_status(cx),
            "This view changed. Select an action again."
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(shell.read_with(cx, |s, _| s.quick.is_some()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }

    #[gpui::test]
    fn quick_actions_replaces_end_timer_and_keeps_other_windows_unchanged(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        play(&shell, cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.enter_full(window, cx);
            quick_actions::set_sleep(quick_actions::Sleep::End, &shell.state, &shell.player, cx);
        });
        cx.run_until_parked();
        assert!(shell.read_with(cx, |shell, _| shell.full_open));
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_keystrokes("s l e e p space 3 0 enter");
        cx.run_until_parked();
        shell.update_in(cx, |shell, _, cx| {
            assert!(shell.full_open);
            assert!(shell.quick.is_none());
            assert!(!shell.state.read(cx).queue().sleep_at_end);
            assert!(shell.player.read(cx).sleep_timer(cx).1);
        });
        cx.simulate_keystrokes("secondary-k");
        cx.run_until_parked();
        cx.simulate_keystrokes("s l e e p space o f f enter");
        cx.run_until_parked();
        shell.update_in(cx, |shell, _, cx| {
            assert!(shell.full_open);
            assert!(!shell.player.read(cx).sleep_timer(cx).1);
        });
    }

    #[gpui::test]
    fn page_song_accessibility_identity_follows_source_not_visible_slot(cx: &mut TestAppContext) {
        use goosic_shell_support::track_order::TrackOrder;
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(900.)));
        turn_to(&shell, "row-fixture", &["b", "a", "b", "c"], cx);
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let nodes = |label: &str, cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let json = window.debug_a11y_tree_json().unwrap();
                let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
                let mut ids: Vec<_> = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .filter(|node| {
                        node["aria"]["role"] == "ListItem" && node["aria"]["label"] == label
                    })
                    .filter_map(|node| {
                        let id = node["accesskit_id"].as_str()?.parse().ok()?;
                        let position = node["aria"]["position_in_set"].as_u64()?;
                        Some((position, accesskit::NodeId(id)))
                    })
                    .collect();
                ids.sort_by_key(|(position, _)| *position);
                ids.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
            })
        };
        // One press only chooses a row. Enter on the chosen one plays it.
        let play = |row: accesskit::NodeId, cx: &mut VisualTestContext| {
            cx.simulate_accessibility_action(accesskit::ActionRequest {
                action: accesskit::Action::Focus,
                target_tree: accesskit::TreeId::ROOT,
                target_node: row,
                data: None,
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("enter");
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: Keystroke::parse("enter").unwrap(),
            });
            cx.run_until_parked();
        };
        let copies = nodes("b", cx);
        assert_eq!(copies.len(), 2);
        assert_ne!(copies[0], copies[1]);
        state.update(cx, |state, cx| {
            state.track_order = TrackOrder::Title;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(nodes("b", cx), copies, "sorting keeps the two source rows");

        state.update(cx, |state, cx| {
            state.track_filter = "a".into();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(nodes("b", cx).is_empty());
        play(copies[0], cx);
        assert!(state.read_with(cx, |state, _| state.queue().entries.is_empty()));

        state.update(cx, |state, cx| {
            state.track_filter = "b".into();
            cx.notify();
        });
        cx.run_until_parked();
        let visible = nodes("b", cx);
        assert_eq!(visible.len(), 2);
        play(visible[1], cx);
        assert_eq!(
            state.read_with(cx, |state, _| state.queue().current),
            Some(1)
        );
        assert_eq!(
            state.read_with(cx, |state, _| state.queue().entries.len()),
            2
        );
    }

    #[gpui::test]
    fn space_on_a_song_of_the_page_is_the_windows(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        state.update(cx, |state, cx| {
            let page = CatalogPage {
                shelves: vec![CatalogShelf {
                    id: "picks".into(),
                    title: "Quick picks".into(),
                    items: vec![song("three")],
                    layout: ShelfLayout::List,
                }],
                tracks: vec![song("one"), song("two")],
                ..Default::default()
            };
            state.page = Some(PageView::from_wire(&page));
            cx.notify();
        });
        cx.run_until_parked();
        // Only a key that nothing in the window took gets this far.
        let left = std::rc::Rc::new(std::cell::Cell::new(0));
        let _heard = cx.update(|_, cx| {
            let left = left.clone();
            cx.observe_keystrokes(move |_, _, _| left.set(left.get() + 1))
        });
        let mut rows = 0;
        for stop in stops(cx) {
            cx.update(|window, cx| window.focus(&stop, cx));
            cx.run_until_parked();
            let row = cx.update(|window, _| song_has_focus(window));
            left.set(0);
            cx.simulate_keystrokes("space");
            assert_eq!(left.get(), usize::from(!row), "a control keeps its Space");
            rows += usize::from(row);
        }
        assert_eq!(rows, 3, "the two songs and the quick pick, not the sidebar");
        shell.read_with(cx, |shell, cx| {
            assert!(shell.state.read(cx).queue().entries.is_empty());
        });
    }

    #[gpui::test]
    fn keyboard_sidebar_editor_changes_only_device_navigation(cx: &mut TestAppContext) {
        use goosic_shell_support::sidebar_visibility::SidebarDestination as K;
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(1100.)));
        shell.update_in(cx, |shell, window, cx| {
            shell.press(Shortcut::Settings, window, cx)
        });
        cx.run_until_parked();
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        let before = state.read_with(cx, |s, _| (s.route.clone(), s.queue()));
        let press = |label: &str, cx: &mut VisualTestContext| {
            for _ in 0..168 {
                cx.simulate_keystrokes("tab");
                cx.run_until_parked();
                let hit = cx.update(|window, _| {
                    let tree: serde_json::Value =
                        serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                    tree["gpui_focus"]
                        .as_str()
                        .is_some_and(|k| tree["nodes"][k]["aria"]["label"] == label)
                });
                if hit {
                    cx.simulate_keystrokes("enter");
                    cx.simulate_event(KeyUpEvent {
                        keystroke: Keystroke::parse("enter").unwrap(),
                    });
                    cx.run_until_parked();
                    return;
                }
            }
            panic!("{label} must be keyboard reachable");
        };
        // Either the title-band pencil or the inline Settings control opens the very same editor.
        press("Edit sidebar", cx);
        press("Show Explore in sidebar", cx);
        cx.update(|_, cx| {
            let v = crate::preferences::Preferences::get(cx).hidden_sidebar_items;
            assert!(!v.shown(K::Explore));
            assert!(v.shown(K::Search) && v.shown(K::Home) && v.shown(K::Settings));
        });
        assert_eq!(
            state.read_with(cx, |s, _| (s.route.clone(), s.queue())),
            before
        );
        press("Restore defaults", cx);
        assert!(cx.update(|_, cx| crate::preferences::Preferences::get(cx)
            .hidden_sidebar_items
            .shown(K::Explore)));
        assert_eq!(
            state.read_with(cx, |s, _| (s.route.clone(), s.queue())),
            before
        );
    }

    /// The window with one queue left for another, and a way back to it.
    fn left_a_queue(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
        let (shell, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(1280.), px(816.)));
        let state = shell.read_with(cx, |shell, _| shell.state.clone());
        state.update(cx, |state, cx| {
            state.play_page(false);
            let other = state.page.as_ref().unwrap().tracks[1].clone();
            state.play_from_shelf(other);
            assert!(!state.ways_back().is_empty());
            cx.notify();
        });
        cx.run_until_parked();
        (shell, cx)
    }

    fn press_key(cx: &mut VisualTestContext, key: &'static str) {
        cx.simulate_keystrokes(key);
        let keystroke = Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyUpEvent { keystroke });
        cx.run_until_parked();
    }

    fn click_on(cx: &mut VisualTestContext, name: &'static str) {
        let at = cx.debug_bounds(name).unwrap().center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_way_back_is_a_circle_that_opens_and_closes(cx: &mut TestAppContext) {
        let (shell, cx) = left_a_queue(cx);
        let waits = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| shell.state.read(cx).ways_back().len() == 1)
        };
        let circle = cx.debug_bounds("way-back").unwrap();
        assert_eq!(circle.size, gpui::size(px(64.), px(64.)));
        assert!(cx.debug_bounds("way-back-return-0").is_none());

        // It opens above the player, and Escape puts it back with the queue still waiting.
        click_on(cx, "way-back");
        let player = cx.debug_bounds("player-place").unwrap();
        assert!(cx.debug_bounds("way-back").is_none());
        assert!(cx.debug_bounds("way-back-clear").unwrap().bottom() < player.top());
        press_key(cx, "escape");
        assert!(cx.debug_bounds("way-back").is_some() && waits(cx));

        // The keyboard is back on the circle, and opens it onto the first choice.
        press_key(cx, "enter");
        assert!(cx.debug_bounds("way-back-return-0").is_some());
        press_key(cx, "down");
        press_key(cx, "enter");
        assert!(!waits(cx), "stayed");
        assert!(cx.debug_bounds("way-back").is_none());
        assert!(cx.debug_bounds("way-back-return-0").is_none());
    }

    #[gpui::test]
    fn escape_is_heard_while_the_circle_is_still_opening(cx: &mut TestAppContext) {
        let (shell, cx) = left_a_queue(cx);
        let moves = |on: bool, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let mut theme = cx.global::<Theme>().clone();
                theme.reduce_motion = !on;
                cx.set_global(theme);
                window.refresh();
            });
            cx.run_until_parked();
        };
        moves(true, cx);
        click_on(cx, "way-back");
        assert!(shell.read_with(cx, |shell, cx| *shell.way_back_open.read(cx)));
        press_key(cx, "escape");
        moves(false, cx);
        assert!(!shell.read_with(cx, |shell, cx| *shell.way_back_open.read(cx)));
        assert!(cx.debug_bounds("way-back").is_some());
    }

    #[gpui::test]
    fn a_quick_second_press_never_clears_and_a_clear_can_be_undone(cx: &mut TestAppContext) {
        let (shell, cx) = left_a_queue(cx);
        let waits = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, cx| shell.state.read(cx).ways_back().len())
        };
        click_on(cx, "way-back");
        let clear = cx.debug_bounds("way-back-clear").unwrap().center();
        let press = |click_count, cx: &mut VisualTestContext| {
            cx.simulate_event(gpui::MouseDownEvent {
                position: clear,
                button: gpui::MouseButton::Left,
                click_count,
                ..Default::default()
            });
            cx.simulate_event(gpui::MouseUpEvent {
                position: clear,
                button: gpui::MouseButton::Left,
                click_count,
                ..Default::default()
            });
            cx.run_until_parked();
        };
        press(2, cx);
        assert_eq!(waits(cx), 1, "a double click");
        press(1, cx);
        assert_eq!(waits(cx), 0);

        let said = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |shell, _| shell.notice.clone().unwrap().to_string())
        };
        let text = said(cx);
        assert!(shell.read_with(cx, |shell, cx| shell
            .state
            .read(cx)
            .can_undo_ways_back(&text)));
        shell.update(cx, |shell, cx| {
            shell.state.update(cx, |state, cx| {
                state.undo_ways_back();
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert_eq!(waits(cx), 1);
        assert_ne!(said(cx), text);
        assert!(cx.debug_bounds("way-back").is_some());
    }

    #[gpui::test]
    fn the_menu_answers_no_press_before_it_can_be_read(cx: &mut TestAppContext) {
        let (shell, cx) = left_a_queue(cx);
        cx.update(|window, cx| {
            let mut theme = cx.global::<Theme>().clone();
            theme.reduce_motion = false;
            cx.set_global(theme);
            window.refresh();
        });
        cx.run_until_parked();
        click_on(cx, "way-back");
        let clear = cx.debug_bounds("way-back-clear").unwrap().center();
        cx.simulate_click(clear, gpui::Modifiers::default());
        assert_eq!(
            shell.read_with(cx, |shell, cx| shell.state.read(cx).ways_back().len()),
            1
        );
    }

    #[gpui::test]
    fn the_way_back_returns_to_the_old_queue(cx: &mut TestAppContext) {
        let (shell, cx) = left_a_queue(cx);
        click_on(cx, "way-back");
        click_on(cx, "way-back-return-0");
        shell.read_with(cx, |shell, cx| {
            let state = shell.state.read(cx);
            assert_eq!(state.current_track().unwrap().video_id, "one");
            // What was playing waits in its turn, so the two can be swapped again.
            assert_eq!(state.ways_back().len(), 1);
        });
        assert!(!shell.read_with(cx, |shell, cx| *shell.way_back_open.read(cx)));
        assert!(cx.debug_bounds("way-back").is_some());
    }

    #[gpui::test]
    fn the_player_gives_way_to_the_circle_and_is_never_covered(cx: &mut TestAppContext) {
        let (shell, cx) = left_a_queue(cx);
        for (width, height) in [
            (1600., 900.),
            (1280., 816.),
            (1010., 700.),
            (740., 700.),
            (600., 700.),
        ] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            cx.run_until_parked();
            let player = cx.debug_bounds("player-place").unwrap();
            let circle = cx.debug_bounds("way-back").unwrap();
            let available = shell.read_with(cx, |shell, _| shell.placement.available());
            assert!(
                !circle.intersects(&player),
                "{width}: {circle:?} {player:?}"
            );
            assert_eq!(
                player.size.height,
                Size::player_height(available),
                "{width}"
            );
            if way_back_stands_beside(available) {
                assert_eq!(circle.right() + ReturnMenu::GAP, player.left(), "{width}");
                assert_eq!(circle.center().y, player.center().y, "{width}");
            } else {
                assert_eq!(circle.left(), player.left(), "{width}");
            }
            // Its name comes up over it, and leaves the player's buttons free.
            cx.simulate_mouse_move(circle.center(), None, gpui::Modifiers::none());
            cx.run_until_parked();
            let name = cx.debug_bounds("label-above").unwrap();
            assert!(name.bottom() < circle.top(), "{width}: {name:?}");
            assert!(!name.intersects(&player), "{width}: {name:?} {player:?}");
            click_on(cx, "way-back");
            let choice = cx.debug_bounds("way-back-clear").unwrap();
            assert!(
                !choice.intersects(&player),
                "{width}: {choice:?} {player:?}"
            );
            press_key(cx, "escape");
        }
    }

    #[gpui::test]
    fn the_search_controls_are_drawn_for_the_page_under_their_glass(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        for dark in [true, false] {
            cx.update(|window, cx| {
                let theme = cx.global::<Theme>().with_appearance(dark);
                cx.set_global(theme);
                shell.update(cx, |shell, cx| {
                    shell.go(Destination::Page(Route::Search), window, cx);
                    cx.notify();
                });
                window.refresh();
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                let window = cx.global::<Theme>().clone();
                let shell = shell.read(cx);
                let over = shell.over_page(&window, cx).colors.text_secondary;
                assert_ne!(over, window.colors.text_secondary);
                assert_eq!(shell.search.read(cx).drawn_with, Some(over));
            });
        }
    }

    #[gpui::test]
    fn space_on_a_sidebar_entry_opens_it(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        let route = |shell: &Shell, cx: &gpui::App| shell.state.read(cx).route.clone();
        let liked = Place::Entity {
            entity: EntityReference::Playlist("LM".into()),
            title: "Liked Music".into(),
        };
        let count = stops(cx).len();
        for place in 1..=count {
            // From the start each time: a press may collapse the sidebar or leave the page.
            turn_to(&shell, "first", &["one", "two"], cx);
            shell.update_in(cx, |shell, window, cx| {
                shell.expanded = true;
                shell.take_focus(window, cx);
                cx.notify();
            });
            cx.run_until_parked();
            for _ in 0..place {
                cx.update(|window, cx| window.focus_next(cx));
                cx.run_until_parked();
            }
            cx.simulate_keystrokes("space");
            let keystroke = Keystroke::parse("space").unwrap();
            cx.simulate_event(KeyUpEvent { keystroke });
            cx.run_until_parked();
            if shell.read_with(cx, route) == liked.key() {
                break;
            }
        }
        assert_eq!(shell.read_with(cx, route), liked.key());
    }

    #[gpui::test]
    fn escape_closes_a_menu_and_leaves_the_full_player(cx: &mut TestAppContext) {
        let (shell, cx) = open(cx);
        play(&shell, cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.enter_full(window, cx);
            let at = gpui::point(px(100.), px(100.));
            shell.choose(Choice::Menu(Kind::Player, at.into(), false), window, cx)
        });
        cx.run_until_parked();
        for full in [true, false] {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert_eq!(shell.read_with(cx, |shell, _| shell.full_open), full);
        }
    }
}

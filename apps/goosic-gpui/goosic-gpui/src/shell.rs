//! The window's root: the page as wide as the window, with the sidebar and the player floating
//! over it. It holds what only the window knows (its width, whether the sidebar is open, how far the
//! page has scrolled), reads everything else from `ShellState`, and carries out its orders.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use goosic_gpui::state::{Order, Place, ShellState};
use goosic_gpui_kit::{
    decor, focus_navigation, focus_region, glass_surface, themed, Artwork, Button, ButtonStyle,
    Glass, Heading, Icon, IconButton, Menu, MenuItem, Popover, Radius, ScrollView, Size, Space,
    TextRole, Theme, Toast,
};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::hero;
use goosic_shell_support::navigation::{EntityReference, Route, SearchFilter};
use goosic_shell_support::{ServiceClient, ServiceClientBuilder};
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, retain_all, Context, Entity,
    FocusHandle, Pixels, ScrollHandle, SharedString, Subscription, Window,
};

use crate::appearance;
use crate::frame;
use crate::hero::{page_theme, visibility, Hero};
use crate::page::{self, Choice, Insets, Showing};
use crate::player::Player;
use crate::player_bar::PlayerBar;
use crate::queue_panel::QueuePanel;
use crate::search::{self, Search};
use crate::sidebar::{self, Destination, Form, Sidebar};

/// How long a notice stays.
const NOTICE: Duration = Duration::from_secs(4);
/// How far from the end of the page the next part is asked for.
const LOAD_AHEAD: Pixels = px(600.);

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
    queue_open: Entity<bool>,
    queue: Entity<QueuePanel>,
    search: Entity<Search>,
    account_open: bool,
    scroll: ScrollHandle,
    notice: Option<SharedString>,
    notices: u64,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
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
        let queue_open = cx.new(|_| false);
        let search = cx.new(|cx| Search::new(state.clone(), cx));
        let queue = {
            let shell = cx.entity().downgrade();
            let choose: page::OnChoose = Rc::new(move |choice, _, cx| {
                let _ = shell.update(cx, |shell, cx| shell.choose(choice, cx));
            });
            cx.new(|_| QueuePanel::new(state.clone(), choose))
        };

        cx.set_global(appearance::theme(window));
        let subscriptions = vec![
            cx.observe(&state, |shell, _, cx| shell.state_changed(cx)),
            cx.observe(&player, |_, _, cx| cx.notify()),
            cx.observe(&volume_open, |_, _, cx| cx.notify()),
            cx.observe(&queue_open, |shell, open, cx| {
                if *open.read(cx) {
                    shell.queue.read(cx).show_current(cx);
                }
                cx.notify();
            }),
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, window, cx| {
                cx.set_global(appearance::theme(window));
                cx.notify();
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
            queue_open,
            queue,
            search,
            account_open: false,
            scroll: ScrollHandle::new(),
            notice: None,
            notices: 0,
            focus,
            _subscriptions: subscriptions,
        };
        // A stored volume or repeat that cannot be read keeps its default.
        let _ = shell.state.update(cx, |state, _| state.load_settings());
        let first = std::env::var("GOOSIC_START_ROUTE")
            .ok()
            .and_then(|raw| start_place(&raw))
            .unwrap_or(Place::Route(Route::Home));
        shell.open(first, false, cx);
        // Development only: open what a press would, so a capture needs no pointer or focus.
        match std::env::var("GOOSIC_SHOW").as_deref() {
            Ok("account") => shell.account_open = true,
            Ok("sidebar") => shell.expanded = !docked,
            Ok("queue") => shell.queue_open.update(cx, |open, _| *open = true),
            Ok("volume") => shell.volume_open.update(cx, |open, _| *open = true),
            Ok(what @ ("scrolled" | "play" | "ending" | "about")) => {
                let what = what.to_owned();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(NOTICE).await;
                    let _ = this.update(cx, |shell, cx| match what.as_str() {
                        "play" => shell.choose(Choice::PlayPage, cx),
                        "ending" => shell.play_to_the_end(cx),
                        "about" => shell.choose(Choice::About, cx),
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
            shell.choose(Choice::Station(Box::new(song)), cx);
        }
        shell
    }

    /// Development only: plays the page, then moves near the end of the first song, so what
    /// follows a song that ends can be watched without waiting for one.
    fn play_to_the_end(&mut self, cx: &mut Context<Self>) {
        self.choose(Choice::PlayPage, cx);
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
        }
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
                Order::Say(text) => self.say(text, cx),
            }
        }
        cx.notify();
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
            Destination::Page(route) => {
                let state = self.state.read(cx);
                let here = state.loading().unwrap_or(&state.route) == route.raw_value();
                if !here || state.failed().is_some() {
                    self.open(Place::Route(route), true, cx);
                }
            }
            Destination::Pending(what) => self.say(format!("{what} isn't connected yet"), cx),
        }
        cx.notify();
    }

    fn choose(&mut self, choice: Choice, cx: &mut Context<Self>) {
        match choice {
            Choice::Open(entity, title) => self.open(Place::Entity { entity, title }, true, cx),
            Choice::About => {
                self.about_open = true;
                cx.notify();
            }
            Choice::Toggle => self.player.update(cx, |player, cx| player.toggle(cx)),
            // What these ask of the player comes back as orders.
            asked => self.state.update(cx, |state, cx| {
                match asked {
                    Choice::Station(song) => state.play_from_shelf(*song),
                    Choice::Row(index) => state.play_from_page(index),
                    Choice::ShufflePage => state.play_page(true),
                    _ => state.play_page(false),
                }
                cx.notify();
            }),
        }
    }

    fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.notices += 1;
        let this_one = self.notices;
        self.notice = Some(text.into());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.notices == this_one {
                    shell.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Shell {
    /// The account's menu, above its row: sign in, and the way to Settings.
    /// TODO(contract C2): the accounts to switch between, browsing as a guest and signing out.
    fn account_menu(&self, form: Form, window: &Window, cx: &mut Context<Self>) -> Menu {
        // Two rows, a line between them and the padding, clear of the row it belongs to.
        const HEIGHT: Pixels = px(81.);
        let row = if form == Form::Docked {
            px(63.)
        } else {
            px(63.) + Size::SIDEBAR_INSET
        };
        let shell = cx.entity().downgrade();
        let choose = |what: &'static str| {
            let shell = shell.clone();
            move |window: &mut Window, cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.go(Destination::Pending(what), window, cx)
                });
            }
        };
        Menu::new("account-menu", "Account")
            .anchor(gpui::point(
                Size::SIDEBAR_INSET + Space::S,
                window.viewport_size().height - row - HEIGHT,
            ))
            .item(
                MenuItem::new("sign-in", "Sign In with Google…")
                    .icon(Icon::Account)
                    .on_click(choose("Sign-in")),
            )
            .item(MenuItem::separator())
            .item(
                MenuItem::new("settings", "Settings…")
                    .icon(Icon::Settings)
                    .on_click(choose("Settings")),
            )
            .on_dismiss({
                let shell = shell.clone();
                move |window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.account_open = false;
                        window.focus(&shell.focus, cx);
                        cx.notify();
                    });
                }
            })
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
        // The overlay floats over the page; only a docked panel or the rail pushes it in.
        let reserved = if form == Form::Docked {
            Size::SIDEBAR_WIDTH
        } else {
            Size::SIDEBAR_INSET + Size::SIDEBAR_RAIL
        };
        // Up Next takes room beside the page, or floats over it in a narrow window.
        let queue_open = *self.queue_open.read(cx);
        let floats = width < Size::NARROW_BELOW;
        let panel = if queue_open && !floats {
            Size::SIDE_PANEL
        } else {
            px(0.)
        };
        let insets = Insets {
            left: reserved + Space::GUTTER,
            right: panel + Space::GUTTER,
        };
        // What the sidebar and the panel leave of the page.
        let visible = width - reserved - panel;

        let shell = cx.entity().downgrade();
        let choose: page::OnChoose = {
            let shell = shell.clone();
            Rc::new(move |choice, _, cx| {
                let _ = shell.update(cx, |shell, cx| shell.choose(choice, cx));
            })
        };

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

        let state = self.state.read(cx);
        let (loading, failed) = (state.loading().is_some(), state.failed().is_some());
        let key = self.at(cx);
        let place = Place::parse(&key);
        let settled = !loading && !failed;
        // As on the Mac: a page the sidebar leads to has no Back; one opened from another does.
        let can_go_back = matches!(place, Some(Place::Entity { .. }))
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
            _ => sidebar::title(&key).into(),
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
        let is_collection = matches!(
            &place,
            Some(Place::Entity {
                entity: EntityReference::Album(_) | EntityReference::Playlist(_),
                ..
            })
        );
        let artist_hero = self.hero.as_ref().filter(|_| settled);
        let tint = Hero::tint(artist_hero);
        let page_theme = if is_artist {
            page_theme(&theme, tint)
        } else {
            theme.clone()
        };
        let hero_height = px(hero::height(f32::from(visible).into()) as f32);
        let scrolled = -self.scroll.offset().y;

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
                count: state.song_count(),
                has_more: page.truncated || state.next_cursor.is_some(),
                current,
                queued: state.page_is_queued() && player.can_toggle(),
                insets,
                width,
                scale: window.scale_factor(),
            });
        let showing = showing.filter(|showing| settled && !showing.page.is_empty());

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
                    .pl(reserved)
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
            _ if loading => page::loading(place.as_ref(), insets),
            Some(showing) => {
                let left = self.scroll.max_offset().y + self.scroll.offset().y;
                wants_more = state.next_cursor.is_some()
                    && !state.loading_more()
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
                let button = reserved + visible / 2. - px(85.);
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
                .child(div().pl(reserved).child(decor::hero_backdrop(
                    art,
                    artist_hero.is_some_and(|hero| hero.portrait),
                    (visible, hero_height),
                    visibility(scrolled, hero_height),
                    tint,
                    &page_theme,
                )))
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
        scroller = if is_artist {
            scroller.fade_edges(false)
        } else {
            scroller.under_title_bar()
        };
        let names_itself = is_artist || is_collection && !failed || on_landing;
        let page = focus_region(
            div()
                // Covers are kept for as long as their page is showing, not for the whole session.
                .image_cache(retain_all(SharedString::from(format!("covers-{key}"))))
                .id("page-region"),
            1,
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .text_color(page_theme.colors.text_primary)
        .children(backdrop)
        .child(themed(
            page_theme.clone(),
            div().size_full().child(
                scroller.child(
                    div()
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

        let title_bar = frame::drag_band("title-band", window, cx).when(can_go_back, |bar| {
            bar.child(
                div()
                    .absolute()
                    .top((Size::TITLE_BAR - Size::CONTROL_HEIGHT) / 2.)
                    .left(insets.left)
                    .child(themed(
                        page_theme,
                        IconButton::new("back", Icon::Back, "Back")
                            .style(ButtonStyle::Glass)
                            .on_click(cx.listener(|shell, _, _, cx| shell.back(cx))),
                    )),
            )
        });

        let on_open = {
            let shell = shell.clone();
            Rc::new(move |to, window: &mut Window, cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| shell.go(to, window, cx));
            })
        };
        let on_account = {
            let shell = shell.clone();
            Rc::new(move |_: &mut Window, cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.account_open = true;
                    cx.notify();
                });
            })
        };
        let account_menu = self
            .account_open
            .then(|| self.account_menu(form, window, cx));
        let on_menu = Rc::new(move |_: &mut Window, cx: &mut gpui::App| {
            let _ = shell.update(cx, |shell, cx| {
                shell.expanded = !shell.expanded;
                cx.notify();
            });
        });

        let available = visible - Size::PLAYER_SIDE_CLEARANCE * 2.;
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
                queue_open: self.queue_open.clone(),
            });

        let up_next = queue_open.then(|| {
            let player = if available < Size::PLAYER_SINGLE_ROW_MINIMUM {
                Size::PLAYER_STACKED_HEIGHT
            } else {
                Size::PLAYER_HEIGHT
            };
            focus_region(div().id("up-next"), 3)
                .role(gpui::Role::Complementary)
                .aria_label("Up Next")
                .absolute()
                .w(Size::SIDE_PANEL)
                .map(|side| {
                    if floats {
                        // Clear of the player, whose button closes it.
                        side.top(Size::TITLE_BAR)
                            .right(Size::SIDEBAR_INSET)
                            .bottom(player + Size::PLAYER_BOTTOM_CLEARANCE * 2.)
                            .rounded(Radius::SIDEBAR)
                            .overflow_hidden()
                            .pt(Space::L)
                    } else {
                        side.top_0().right_0().bottom_0().pt(Size::TITLE_BAR)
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
                .child(div().relative().size_full().child(self.queue.clone()))
        });

        focus_navigation(div().id("shell").track_focus(&self.focus))
            .on_key_down(
                cx.listener(|shell, event: &gpui::KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    if key.modifiers.secondary(cx) && key.key == "f" {
                        shell.open_search(window, cx);
                        cx.stop_propagation();
                    } else if key.key == "escape" && shell.expanded && !shell.docked {
                        shell.expanded = false;
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme.colors.background)
            .text_color(theme.colors.text_primary)
            .font_family(".SystemUIFont")
            .child(page)
            .child(title_bar)
            .when(on_search, |root| {
                root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(reserved)
                        .w(visible)
                        .child(self.search.clone()),
                )
            })
            .children(up_next)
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
            .child(Sidebar {
                form,
                width: Size::SIDEBAR_WIDTH,
                current: if on_search {
                    Some(Route::Search)
                } else {
                    Route::from_raw(&key)
                },
                on_open,
                on_menu,
                on_account,
            })
            .children(account_menu)
            .children(about)
            .children(self.notice.clone().map(|text| Toast::new("notice", text)))
            .children(frame::caption(window, &theme))
            .children(frame::edges(window, &theme))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

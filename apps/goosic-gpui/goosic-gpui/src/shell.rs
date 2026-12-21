//! The window's root: the page as wide as the window, with the sidebar and the player floating
//! over it. It holds what only the window knows (its width, whether the sidebar is open, the page
//! asked for but not yet here) and reads everything else from `ShellState`.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use goosic_gpui::state::{ShellState, Unavailable};
use goosic_gpui_kit::{
    focus_navigation, focus_region, Button, ButtonStyle, Heading, Icon, IconButton, Menu, MenuItem,
    ScrollView, Size, Space, Theme, Toast,
};
use goosic_shell_support::catalog::CardAction;
use goosic_shell_support::navigation::Route;
use goosic_shell_support::{ServiceClient, ServiceClientBuilder};
use gpui::{
    div, prelude::*, px, retain_all, Context, Entity, FocusHandle, Pixels, ScrollHandle,
    SharedString, Subscription, Window,
};

use crate::appearance;
use crate::frame;
use crate::page::{self, Insets};
use crate::player::{Player, Song};
use crate::player_bar::PlayerBar;
use crate::sidebar::{self, Destination, Form, Sidebar};

/// How long a notice stays.
const NOTICE: Duration = Duration::from_secs(4);
/// How far from the end of the page the next part is asked for.
const LOAD_AHEAD: Pixels = px(600.);

pub struct Shell {
    state: Entity<ShellState>,
    player: Entity<Player>,
    /// The page asked for and not yet answered.
    requested: Option<String>,
    /// The page that did not load.
    failed: Option<String>,
    loading_more: bool,
    more_failed: bool,
    docked: bool,
    expanded: bool,
    volume_open: Entity<bool>,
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

        cx.set_global(appearance::theme(window));
        let subscriptions = vec![
            cx.observe(&state, |shell, _, cx| shell.state_changed(cx)),
            cx.observe(&player, |_, _, cx| cx.notify()),
            cx.observe(&volume_open, |_, _, cx| cx.notify()),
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
            requested: None,
            failed: None,
            loading_more: false,
            more_failed: false,
            docked,
            expanded: docked,
            volume_open,
            account_open: false,
            scroll: ScrollHandle::new(),
            notice: None,
            notices: 0,
            focus,
            _subscriptions: subscriptions,
        };
        let first = std::env::var("GOOSIC_START_ROUTE")
            .ok()
            .and_then(|raw| Route::from_raw(&raw))
            .unwrap_or(Route::Home);
        shell.open(first.raw_value().into(), false, cx);
        // Development only: open what a press would, so a capture needs no pointer or focus.
        match std::env::var("GOOSIC_SHOW").as_deref() {
            Ok("account") => shell.account_open = true,
            Ok("sidebar") => shell.expanded = !docked,
            Ok("volume") => shell.volume_open.update(cx, |open, _| *open = true),
            Ok("scrolled") => {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(NOTICE).await;
                    let _ = this.update(cx, |shell, cx| {
                        shell.scroll.set_offset(gpui::point(px(0.), px(-140.)));
                        cx.notify();
                    });
                })
                .detach();
            }
            _ => {}
        }
        // Development only: a song without the queue, to exercise the player end to end.
        if let Ok(video_id) = std::env::var("GOOSIC_DEMO_SONG") {
            shell.player.update(cx, |player, cx| {
                player.play(
                    Song {
                        video_id,
                        title: "Demo song".into(),
                        subtitle: "Development playback check".into(),
                        thumbnail: None,
                    },
                    cx,
                )
            });
        }
        shell
    }

    fn open(&mut self, route: String, remember: bool, cx: &mut Context<Self>) {
        let asked = self.state.update(cx, |state, _| {
            state.load_route(route.clone(), remember, None)
        });
        self.asked(route, asked, cx);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        let Some(route) = self.state.read(cx).history.last().cloned() else {
            return;
        };
        let asked = self.state.update(cx, |state, _| state.go_back());
        self.asked(route, asked, cx);
    }

    fn asked(&mut self, route: String, asked: Result<(), Unavailable>, cx: &mut Context<Self>) {
        self.loading_more = false;
        self.more_failed = false;
        (self.requested, self.failed) = match asked {
            Ok(()) => (Some(route), None),
            Err(_) => (None, Some(route)),
        };
        cx.notify();
    }

    /// `ShellState` notifies when the request it holds is answered, and when a sample lands.
    fn state_changed(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.page_failed {
            if let Some(route) = self.requested.take() {
                self.failed = Some(route);
            }
            if self.loading_more {
                self.loading_more = false;
                self.more_failed = true;
            }
        } else if self.requested.as_deref() == Some(&state.route) {
            self.requested = None;
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        cx.notify();
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        self.loading_more = self.state.update(cx, |state, _| state.load_more()).is_ok();
        self.more_failed = !self.loading_more;
        cx.notify();
    }

    fn go(&mut self, to: Destination, cx: &mut Context<Self>) {
        if !self.docked {
            self.expanded = false;
        }
        match to {
            Destination::Page(route) => {
                let route = route.raw_value();
                let here = self
                    .requested
                    .as_deref()
                    .unwrap_or(&self.state.read(cx).route)
                    == route;
                if !here || self.failed.is_some() {
                    self.open(route.into(), true, cx);
                }
            }
            Destination::Pending(what) => self.say(format!("{what} isn't connected yet"), cx),
        }
        cx.notify();
    }

    /// TODO(contract C2): `play_from_shelf` and `open_entity` refuse until their providers land.
    fn choose(&mut self, action: &CardAction, cx: &mut Context<Self>) {
        let what = match action {
            CardAction::Play(_) => "Playing a song from a page",
            CardAction::Show(_) => "Opening this page",
        };
        self.say(format!("{what} isn't connected yet"), cx);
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
            move |_: &mut Window, cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| shell.go(Destination::Pending(what), cx));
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
        let insets = Insets {
            left: reserved + Space::GUTTER,
            right: Space::GUTTER,
        };

        let shell = cx.entity().downgrade();
        let choose: page::OnChoose = {
            let shell = shell.clone();
            Rc::new(move |action, _, cx| {
                let _ = shell.update(cx, |shell, cx| shell.choose(action, cx));
            })
        };

        let state = self.state.read(cx);
        let showing = self
            .requested
            .as_deref()
            .or(self.failed.as_deref())
            .unwrap_or(&state.route)
            .to_owned();
        // As on the Mac: a page the sidebar leads to has no Back; one opened from another does.
        let can_go_back = !state.history.is_empty() && Route::from_raw(&showing).is_none();
        let title = sidebar::title(&showing);
        let mut wants_more = false;
        let mut sections = if self.requested.is_some() {
            page::loading(insets)
        } else if self.failed.is_some() {
            let retry = showing.clone();
            vec![page::message(
                format!("{title} didn't load").into(),
                "Check your connection, then try again.".into(),
                Some(
                    Button::new("retry", "Try again")
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            // A page that failed was never remembered, so going there is still
                            // a step forward unless it is the page already showing.
                            let remember = shell.state.read(cx).route != retry;
                            shell.open(retry.clone(), remember, cx);
                        }))
                        .into_any_element(),
                ),
                insets,
                &theme,
            )]
        } else {
            match &state.page {
                Some(page) if !page.is_empty() => {
                    let left = self.scroll.max_offset().y + self.scroll.offset().y;
                    wants_more = state.next_cursor.is_some()
                        && !self.loading_more
                        && !self.more_failed
                        && left < LOAD_AHEAD;
                    page::loaded(
                        page,
                        state.song_count(),
                        insets,
                        (width, window.scale_factor()),
                        &choose,
                        &theme,
                    )
                }
                _ => vec![page::message(
                    "Nothing here yet".into(),
                    format!("{title} came back empty.").into(),
                    None,
                    insets,
                    &theme,
                )],
            }
        };
        if self.more_failed {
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
        if wants_more {
            cx.defer_in(window, |shell, _, cx| {
                if !shell.loading_more && shell.requested.is_none() {
                    shell.load_more(cx);
                }
            });
        }

        let page = focus_region(
            div()
                // Covers are kept for as long as their page is showing, not for the whole session.
                .image_cache(retain_all(SharedString::from(format!("covers-{showing}"))))
                .id("page-region"),
            1,
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            ScrollView::new("page", title)
                .track(self.scroll.clone())
                .under_title_bar()
                .content_insets(
                    Size::TITLE_BAR + Space::XL,
                    goosic_gpui_kit::scroll::default_bottom_inset(),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(Space::SHELF_GAP)
                        .child(
                            div()
                                .pl(insets.left)
                                .child(Heading::new("page-title", title, 1)),
                        )
                        .children(sections),
                ),
        );

        let title_bar = frame::drag_band("title-band", window, cx).when(can_go_back, |bar| {
            bar.child(
                div()
                    .absolute()
                    .top((Size::TITLE_BAR - Size::CONTROL_HEIGHT) / 2.)
                    .left(insets.left)
                    .child(
                        IconButton::new("back", Icon::Back, "Back")
                            .style(ButtonStyle::Glass)
                            .on_click(cx.listener(|shell, _, _, cx| shell.back(cx))),
                    ),
            )
        });

        let on_open = {
            let shell = shell.clone();
            Rc::new(move |to, _: &mut Window, cx: &mut gpui::App| {
                let _ = shell.update(cx, |shell, cx| shell.go(to, cx));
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

        let available = width - reserved - Size::PLAYER_SIDE_CLEARANCE * 2.;
        let player = focus_region(div().id("player-region"), 2)
            .absolute()
            .bottom(Size::PLAYER_BOTTOM_CLEARANCE)
            .left(reserved + Size::PLAYER_SIDE_CLEARANCE)
            .w(available)
            .flex()
            .justify_center()
            .child(PlayerBar {
                player: self.player.clone(),
                available,
                volume_open: self.volume_open.clone(),
            });

        focus_navigation(div().id("shell").track_focus(&self.focus))
            .on_key_down(cx.listener(|shell, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && shell.expanded && !shell.docked {
                    shell.expanded = false;
                    cx.notify();
                }
            }))
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme.colors.background)
            .text_color(theme.colors.text_primary)
            .font_family(".SystemUIFont")
            .child(page)
            .child(title_bar)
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
                current: Route::from_raw(&showing),
                on_open,
                on_menu,
                on_account,
            })
            .children(account_menu)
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

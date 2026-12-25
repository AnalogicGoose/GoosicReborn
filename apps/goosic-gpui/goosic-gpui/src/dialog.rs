//! What Goosic asks before a change it cannot take back, and for a playlist's name.

use std::rc::Rc;

use goosic_gpui::state::ShellState;
use goosic_gpui::web_host::protocol::Privacy;
use goosic_gpui_kit::motion::appear;
use goosic_gpui_kit::{
    glass_surface, Button, ButtonStyle, Glass, Motion, Radius, Segmented, Space, TextField,
    TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::catalog::Track;
#[cfg(target_os = "macos")]
use goosic_shell_support::update_feed::releases_page;
#[cfg(not(target_os = "macos"))]
use goosic_shell_support::update_feed::{releases_page, FeedOffer};
use goosic_shell_support::updates::UpdateChannel;
use gpui::{
    deferred, div, prelude::*, px, relative, Context, Entity, FocusHandle, ScrollHandle,
    SharedString, Subscription, Window,
};

use crate::whats_new::{self, Block, ChangelogFilter, ReleaseChannel, ReleaseNotes};

/// What to ask, with the id and the name it is about.
#[derive(Clone)]
pub enum Ask {
    /// The song it starts with, if one was chosen.
    NewPlaylist(Option<Box<Track>>),
    Rename(String, String),
    Delete(String, String),
    SignOut(String, String),
    WhatsNew,
    Changelog,
    #[cfg(not(target_os = "macos"))]
    Update(FeedOffer),
}

const PRIVACIES: [(Privacy, &str); 3] = [
    (Privacy::Private, "Private"),
    (Privacy::Unlisted, "Unlisted"),
    (Privacy::Public, "Public"),
];

pub struct Dialog {
    ask: Ask,
    state: Entity<ShellState>,
    field: Option<Entity<TextField>>,
    privacy: usize,
    scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    changelog_filter: ChangelogFilter,
    selected_release: usize,
    pending_scroll: Option<usize>,
    focus: FocusHandle,
    focused: bool,
    /// It was given the keyboard back, in the middle of whatever was being typed.
    handed_back: bool,
    on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
    _subscriptions: Vec<Subscription>,
}

fn default_channel(state: &ShellState) -> UpdateChannel {
    state
        .settings
        .as_ref()
        .map(|s| UpdateChannel::parse(&s.update_channel))
        .unwrap_or_else(|| {
            if option_env!("GOOSIC_VERSION").is_some_and(|v| v.contains("-beta.")) {
                UpdateChannel::Experimental
            } else {
                UpdateChannel::Stable
            }
        })
}

fn channel_badge(channel: ReleaseChannel, theme: &Theme) -> impl IntoElement {
    let (bg, fg) = match channel {
        ReleaseChannel::Experimental => (theme.colors.fill_strong, theme.colors.text_primary),
        ReleaseChannel::Stable => (theme.colors.fill, theme.colors.text_secondary),
    };
    div()
        .flex_none()
        .px(px(10.))
        .py(px(3.))
        .rounded_full()
        .bg(bg)
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(channel.label())
}

fn release_sections(notes: &ReleaseNotes, theme: &Theme) -> Vec<gpui::Div> {
    let body = theme.text(TextRole::Body);
    let line = px(20.);
    notes
        .sections
        .iter()
        .map(|section| {
            div()
                .flex()
                .flex_col()
                .gap(Space::XS)
                .child(
                    div()
                        .text_size(body.size)
                        .line_height(line)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.colors.text_primary)
                        .child(section.title.clone()),
                )
                .children(section.blocks.iter().map(|block| {
                    let text = div()
                        .text_size(body.size)
                        .line_height(line)
                        .text_color(theme.colors.text_secondary);
                    match block {
                        Block::Paragraph(paragraph) => text.child(paragraph.clone()),
                        // A hanging bullet, so a wrapped line lines up with the words above it.
                        Block::Bullet(item) => div()
                            .flex()
                            .gap(Space::S)
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(10.))
                                    .text_size(body.size)
                                    .line_height(line)
                                    .text_color(theme.colors.text_tertiary)
                                    .child("•"),
                            )
                            .child(text.flex_1().min_w_0().child(item.clone())),
                    }
                }))
        })
        .collect()
}

/// One release in the Changelog: a section of the sheet, ruled off from the one above it. Every
/// release is a direct child of the list, so the sidebar can scroll to it by index.
fn render_release(notes: &ReleaseNotes, first: bool, theme: &Theme) -> impl IntoElement {
    let title = theme.text(TextRole::PageTitle);
    let secondary = theme.text(TextRole::Secondary);
    let is_current = option_env!("GOOSIC_VERSION") == Some(notes.version.as_str());
    let sections = release_sections(notes, theme);

    div()
        .flex_none()
        .w_full()
        .flex()
        .flex_col()
        .gap(Space::L)
        .when(!first, |release| {
            release
                .mt(Space::XL)
                .pt(Space::XL)
                .border_t_1()
                .border_color(theme.colors.hairline)
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(Space::S)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(Space::S)
                        .child(channel_badge(notes.channel, theme))
                        .child(
                            div()
                                .text_size(secondary.size)
                                .text_color(theme.colors.text_tertiary)
                                .child(if is_current {
                                    format!("Version {} · Installed", notes.version)
                                } else {
                                    format!("Version {}", notes.version)
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(22.))
                        .line_height(px(28.))
                        .font_weight(title.weight)
                        .child(notes.headline.clone()),
                )
                .children(notes.intro.iter().map(|paragraph| {
                    div()
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .text_color(theme.colors.text_secondary)
                        .child(paragraph.clone())
                })),
        )
        .when(!sections.is_empty(), |release| {
            release.child(div().flex().flex_col().gap(Space::L).children(sections))
        })
}

impl Dialog {
    pub fn new(
        ask: Ask,
        state: Entity<ShellState>,
        on_close: Rc<dyn Fn(&mut Window, &mut gpui::App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = match &ask {
            Ask::NewPlaylist(_) => Some(String::new()),
            Ask::Rename(_, name) => Some(name.clone()),
            _ => None,
        };
        let field = name.map(|name| {
            let field = cx.new(|cx| TextField::new(cx, "Name", "Playlist name"));
            field.update(cx, |field, cx| field.set_text(name, cx));
            field
        });
        let mut subscriptions = Vec::new();
        if let Some(field) = &field {
            subscriptions.push(
                cx.subscribe_in(field, window, |dialog, _, event, window, cx| match event {
                    TextFieldEvent::Changed(_) => cx.notify(),
                    TextFieldEvent::Submitted(_) => dialog.accept(window, cx),
                    TextFieldEvent::Cancelled => dialog.close(window, cx),
                }),
            );
        }
        if matches!(ask, Ask::WhatsNew | Ask::Changelog) && state.read(cx).settings.is_none() {
            subscriptions.push(cx.observe(&state, |dialog, state, cx| {
                if let Some(settings) = state.read(cx).settings.as_ref() {
                    let channel = UpdateChannel::parse(&settings.update_channel);
                    dialog.changelog_filter = ChangelogFilter::default_for(channel);
                    dialog.selected_release = 0;
                    dialog.pending_scroll = None;
                }
                cx.notify();
            }));
        }
        #[cfg(not(target_os = "macos"))]
        if matches!(ask, Ask::Update(_)) {
            subscriptions.push(cx.observe_global::<crate::updater::Updates>(|_, cx| cx.notify()));
        }
        let changelog_filter = ChangelogFilter::default_for(default_channel(state.read(cx)));
        Self {
            ask,
            state,
            field,
            privacy: 0,
            scroll: ScrollHandle::new(),
            nav_scroll: ScrollHandle::new(),
            changelog_filter,
            selected_release: 0,
            pending_scroll: None,
            focus: cx.focus_handle(),
            focused: false,
            handed_back: false,
            on_close,
            _subscriptions: subscriptions,
        }
    }

    /// Gives the keyboard to the question itself, when what had it inside is gone.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.handed_back = true;
        window.focus(&self.focus, cx);
    }

    /// Whether Return with nothing in focus answers yes. What takes something away stops
    /// listening for it once the keyboard was handed back: that Return may have been meant for
    /// what is gone. Its buttons and Escape still answer.
    fn takes_return(&self) -> bool {
        !(self.handed_back && matches!(self.ask, Ask::Delete(..) | Ask::SignOut(..)))
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let close = self.on_close.clone();
        window.defer(cx, move |window, cx| close(window, cx));
    }

    fn name(&self, cx: &gpui::App) -> String {
        let field = self.field.as_ref();
        field.map_or(String::new(), |field| {
            field.read(cx).text().trim().to_owned()
        })
    }

    fn ready(&self, cx: &gpui::App) -> bool {
        self.field.is_none() || !self.name(cx).is_empty()
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let name = self.name(cx);
        let privacy = PRIVACIES[self.privacy].0;
        match &self.ask {
            Ask::WhatsNew | Ask::Changelog => {}
            #[cfg(not(target_os = "macos"))]
            Ask::Update(_) => {}
            _ => {
                self.state.update(cx, |state, cx| {
                    // A refusal is said by the state itself.
                    let _ = match &self.ask {
                        Ask::NewPlaylist(first) => {
                            state.create_playlist(&name, privacy, first.as_deref())
                        }
                        Ask::Rename(id, old) if *old == name => {
                            let _ = id;
                            Ok(())
                        }
                        Ask::Rename(id, _) => state.rename_playlist(id, &name),
                        Ask::Delete(id, title) => state.delete_playlist(id, title),
                        Ask::SignOut(id, _) => state.remove_account(id),
                        Ask::WhatsNew | Ask::Changelog => Ok(()),
                        #[cfg(not(target_os = "macos"))]
                        Ask::Update(_) => Ok(()),
                    };
                    cx.notify();
                });
            }
        }
        self.close(window, cx);
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(not(target_os = "macos"))]
        if let Ask::Update(offer) = &self.ask {
            crate::updater::Updates::dismiss_prompt(offer.build, cx);
        }
        self.close(window, cx);
    }

    fn scroll_to_release(&mut self, index: usize, window: &Window) {
        let view = self.scroll.bounds();
        let Some(row) = self.scroll.bounds_for_item(index) else {
            self.pending_scroll = Some(index);
            window.request_animation_frame();
            return;
        };
        let to = (view.top() - row.top()).clamp(-self.scroll.max_offset().y, px(0.));
        self.scroll.set_offset(gpui::point(px(0.), to));
        self.pending_scroll = None;
    }

    fn open_changelog(&mut self, cx: &mut Context<Self>) {
        self.ask = Ask::Changelog;
        self.changelog_filter = ChangelogFilter::default_for(default_channel(self.state.read(cx)));
        self.selected_release = 0;
        self.pending_scroll = None;
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.nav_scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.focused, true) {
            let focus = match &self.field {
                Some(field) => field.read(cx).focus_handle(),
                None => self.focus.clone(),
            };
            window.focus(&focus, cx);
        }
        if matches!(self.ask, Ask::Changelog) {
            if let Some(index) = self.pending_scroll {
                self.scroll_to_release(index, window);
            }
        }
        let theme = cx.global::<Theme>().clone();
        let shown = appear("dialog-shown", Motion::Popup, window, cx);
        let card = match &self.ask {
            Ask::WhatsNew => self.render_whats_new(shown, &theme, cx).into_any_element(),
            Ask::Changelog => self
                .render_changelog(shown, &theme, window, cx)
                .into_any_element(),
            #[cfg(not(target_os = "macos"))]
            Ask::Update(offer) => self
                .render_update(offer.clone(), shown, &theme, cx)
                .into_any_element(),
            _ => self.render_standard(shown, &theme, cx).into_any_element(),
        };
        let is_changelog = matches!(self.ask, Ask::Changelog);
        deferred(
            div()
                .id("dialog-scrim")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                // The Changelog covers most of the page, so the page steps further back.
                .bg(gpui::black().opacity(if is_changelog { 0.4 } else { 0.28 }))
                .justify_center()
                .opacity(shown)
                .on_key_down(
                    cx.listener(|dialog, event: &gpui::KeyDownEvent, window, cx| {
                        // Nothing under a question hears the keyboard.
                        match event.keystroke.key.as_str() {
                            "escape" => dialog.dismiss(window, cx),
                            "enter" if dialog.focus.is_focused(window) && dialog.takes_return() => {
                                dialog.accept(window, cx)
                            }
                            _ => {}
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(card),
        )
        .priority(2)
    }
}

impl Dialog {
    fn render_standard(
        &self,
        shown: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (title, detail, accept): (SharedString, Option<String>, &str) = match &self.ask {
            Ask::NewPlaylist(first) => (
                "New Playlist".into(),
                first
                    .as_ref()
                    .map(|track| format!("It starts with “{}”.", track.title)),
                "Create",
            ),
            Ask::Rename(..) => ("Rename Playlist".into(), None, "Rename"),
            Ask::Delete(_, title) => (
                format!("Delete “{title}”?").into(),
                Some("It is deleted from YouTube Music too, and can't be brought back.".into()),
                "Delete",
            ),
            Ask::SignOut(_, name) => (
                format!("Sign out of {name}?").into(),
                Some(
                    "Its sign-in is deleted from this computer. Your library on YouTube Music \
                     stays as it is."
                        .into(),
                ),
                "Sign Out",
            ),
            Ask::WhatsNew => ("What's New".into(), None, "Done"),
            Ask::Changelog => ("Changelog".into(), None, "Done"),
            #[cfg(not(target_os = "macos"))]
            Ask::Update(_) => ("Update".into(), None, "Install"),
        };
        let (large, small) = (theme.text(TextRole::ShelfTitle), theme.text(TextRole::Body));
        let dialog = cx.entity().downgrade();
        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(title.clone())
            .when_some(detail.clone(), |card, detail| card.aria_description(detail))
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(px(380.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(glass_surface(Glass::Card, theme))
            .child(
                div()
                    .relative()
                    .text_size(large.size)
                    .line_height(large.line_height)
                    .font_weight(large.weight)
                    .child(title),
            )
            .children(detail.map(|detail| {
                div()
                    .relative()
                    .text_size(small.size)
                    .line_height(px(18.))
                    .text_color(theme.colors.text_secondary)
                    .child(detail)
            }))
            .children(
                self.field
                    .clone()
                    .map(|field| div().relative().child(field)),
            )
            .when(matches!(self.ask, Ask::NewPlaylist(_)), |card| {
                let names = PRIVACIES.iter().map(|(_, name)| (*name).into()).collect();
                card.child(
                    div().relative().flex().child(
                        Segmented::new("privacy", "Who can see this playlist", names, self.privacy)
                            .on_select(move |index, _, cx| {
                                let _ = dialog.update(cx, |dialog, cx| {
                                    dialog.privacy = index;
                                    cx.notify();
                                });
                            }),
                    ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_end()
                    .gap(Space::S)
                    .child(
                        Button::new("cancel", "Cancel").on_click(
                            cx.listener(|dialog, _, window, cx| dialog.close(window, cx)),
                        ),
                    )
                    .child(
                        Button::new("accept", accept)
                            .style(ButtonStyle::Primary)
                            .disabled(!self.ready(cx))
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.accept(window, cx)),
                            ),
                    ),
            )
    }

    fn render_whats_new(
        &self,
        shown: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let channel = default_channel(self.state.read(cx));
        let notes = whats_new::current_for(option_env!("GOOSIC_VERSION"), channel);
        let releases = releases_page(channel);
        let large = theme.text(TextRole::ShelfTitle);
        let secondary = theme.text(TextRole::Secondary);
        let is_current = option_env!("GOOSIC_VERSION") == Some(notes.version.as_str());
        let sections = release_sections(&notes, theme);

        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(notes.headline.clone())
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(px(540.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(glass_surface(Glass::Card, theme))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(Space::S)
                            .child(channel_badge(notes.channel, theme))
                            .when(is_current, |row| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.colors.text_tertiary)
                                        .child("Current"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(large.size)
                            .line_height(large.line_height)
                            .font_weight(large.weight)
                            .child(notes.headline),
                    )
                    .children(notes.intro.into_iter().map(|paragraph| {
                        div()
                            .text_size(secondary.size)
                            .line_height(px(18.))
                            .text_color(secondary.color)
                            .child(paragraph)
                    })),
            )
            .when(!sections.is_empty(), |card| {
                card.child(
                    div()
                        .id("whats-new-scroll")
                        .relative()
                        .max_h(px(380.))
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .pr(Space::S)
                        .flex()
                        .flex_col()
                        .gap(Space::M)
                        .children(sections),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(Space::S)
                    .child(
                        div()
                            .flex()
                            .gap(Space::S)
                            .child(Button::new("whats-new-all", "Full Changelog").on_click(
                                cx.listener(|dialog, _, _, cx| dialog.open_changelog(cx)),
                            ))
                            .child(
                                Button::new("whats-new-github", "View on GitHub")
                                    .on_click(move |_, _, cx| cx.open_url(releases)),
                            ),
                    )
                    .child(
                        Button::new("whats-new-done", "Done")
                            .style(ButtonStyle::Primary)
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.close(window, cx)),
                            ),
                    ),
            )
    }

    fn render_changelog(
        &self,
        shown: f32,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let channel = default_channel(self.state.read(cx));
        let releases_url = releases_page(channel);
        let all_releases = whats_new::all();
        let visible = whats_new::filter(&all_releases, self.changelog_filter);
        let selected = self.selected_release.min(visible.len().saturating_sub(1));
        let filter_idx = ChangelogFilter::ALL
            .iter()
            .position(|item| *item == self.changelog_filter)
            .unwrap_or(0);
        let heading = theme.text(TextRole::ShelfTitle);
        let secondary = theme.text(TextRole::Secondary);
        let dialog = cx.entity().downgrade();
        // One sheet, like the system's own: a margin all round, never wider than reads well.
        let viewport = window.viewport_size();
        let width = (viewport.width - px(96.)).clamp(px(560.), px(920.));
        let height = (viewport.height - px(96.)).clamp(px(360.), px(760.));
        let count_label = if visible.len() == 1 {
            "1 release".to_owned()
        } else {
            format!("{} releases", visible.len())
        };

        let filter_strip = div()
            .id("changelog-filter")
            .role(gpui::Role::RadioGroup)
            .aria_label("Release type")
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(Radius::CONTROL)
            .bg(theme.colors.fill)
            .children(
                ChangelogFilter::ALL
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let active = index == filter_idx;
                        let dialog = dialog.clone();
                        div()
                            .id(SharedString::from(format!("changelog-filter-{index}")))
                            .role(gpui::Role::RadioButton)
                            .aria_label(item.label())
                            .aria_selected(active)
                            .px(Space::M)
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .when(active, |pill| {
                                pill.bg(theme.colors.fill_strong)
                                    .text_color(theme.colors.text_primary)
                            })
                            .when(!active, |pill| {
                                pill.text_color(theme.colors.text_secondary)
                                    .hover(|style| style.bg(theme.colors.fill_hover))
                            })
                            .on_click(move |_, _, cx| {
                                let _ = dialog.update(cx, |dialog, cx| {
                                    dialog.changelog_filter = ChangelogFilter::ALL[index];
                                    dialog.selected_release = 0;
                                    dialog.pending_scroll = None;
                                    dialog.scroll.set_offset(gpui::point(px(0.), px(0.)));
                                    dialog.nav_scroll.set_offset(gpui::point(px(0.), px(0.)));
                                    cx.notify();
                                });
                            })
                            .child(item.label())
                    }),
            );

        let show_channel = self.changelog_filter == ChangelogFilter::All;
        let nav_items: Vec<_> = visible
            .iter()
            .enumerate()
            .map(|(index, release)| {
                let active = index == selected;
                let dialog = dialog.clone();
                div()
                    .id(SharedString::from(format!("changelog-nav-{index}")))
                    .flex_none()
                    .px(Space::S)
                    .py(px(6.))
                    .rounded(Radius::SIDEBAR_ROW)
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .when(active, |item| item.bg(theme.colors.selection))
                    .when(!active, |item| {
                        item.hover(|style| style.bg(theme.colors.fill_hover))
                    })
                    .on_click(move |_, window, cx| {
                        let _ = dialog.update(cx, |dialog, cx| {
                            dialog.selected_release = index;
                            dialog.scroll_to_release(index, window);
                            cx.notify();
                        });
                    })
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(17.))
                            .text_color(theme.colors.text_primary)
                            .when(active, |label| {
                                label.font_weight(gpui::FontWeight::SEMIBOLD)
                            })
                            .truncate()
                            .child(release.headline.clone()),
                    )
                    // The filter already says which kind every release is, unless it shows all.
                    .when(show_channel, |item| {
                        item.child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .text_color(theme.colors.text_tertiary)
                                .truncate()
                                .child(release.channel.label()),
                        )
                    })
            })
            .collect();

        let releases = visible
            .iter()
            .enumerate()
            .map(|(index, release)| render_release(release, index == 0, theme));

        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label("Changelog")
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(width)
            .h(height)
            .rounded(Radius::POPOVER)
            .flex()
            .flex_col()
            .text_color(theme.colors.text_primary)
            // The sheet is the only glass: a glass for every part would stack, and let the page
            // underneath show through each one.
            .child(glass_surface(Glass::Card, theme))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .h(px(56.))
                    .px(Space::L)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(Space::M)
                    .border_b_1()
                    .border_color(theme.colors.hairline)
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(Space::S)
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(heading.size)
                                    .line_height(heading.line_height)
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child("Changelog"),
                            )
                            .child(
                                div()
                                    .text_size(secondary.size)
                                    .text_color(theme.colors.text_tertiary)
                                    .truncate()
                                    .child(count_label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(Space::S)
                            .child(filter_strip)
                            .child(
                                Button::new("changelog-github", "GitHub")
                                    .on_click(move |_, _, cx| cx.open_url(releases_url)),
                            )
                            .child(
                                Button::new("changelog-done", "Done")
                                    .style(ButtonStyle::Primary)
                                    .on_click(cx.listener(|dialog, _, window, cx| {
                                        dialog.close(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id("changelog-nav")
                            .w(px(208.))
                            .flex_none()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.nav_scroll)
                            .p(Space::S)
                            .border_r_1()
                            .border_color(theme.colors.hairline)
                            .bg(theme.colors.fill)
                            .rounded_bl(Radius::POPOVER)
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(nav_items),
                    )
                    .child(
                        div()
                            .id("changelog-list")
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(px(32.))
                            .pt(px(28.))
                            .pb(px(40.))
                            .flex()
                            .flex_col()
                            .children(releases),
                    ),
            )
    }

    #[cfg(not(target_os = "macos"))]
    fn render_update(
        &self,
        offer: FeedOffer,
        shown: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use crate::updater::{self, Status, Updates};

        let status = cx.global::<Updates>().status.clone();
        let can_install = updater::updates_itself();
        let large = theme.text(TextRole::ShelfTitle);
        let body = theme.text(TextRole::Body);

        let (title, detail, progress) = match &status {
            Status::Downloading(active, percent) => (
                format!("Updating to Goosic {}", active.title),
                format!("Downloading update… {percent}%"),
                Some(*percent),
            ),
            Status::Failed(why) => (
                format!("Update to Goosic {} failed", offer.title),
                (*why).to_owned(),
                None,
            ),
            _ => (
                format!("Goosic {} is available", offer.title),
                if can_install {
                    "Installing closes Goosic and reopens it once the update finishes.".into()
                } else {
                    "This copy cannot update itself automatically. Download the new release from GitHub."
                        .into()
                },
                None,
            ),
        };

        let page_url = offer.page.clone();
        let footer = match &status {
            Status::Downloading(..) => div().relative().flex().justify_end().gap(Space::S).child(
                Button::new("update-hide", "Hide")
                    .on_click(cx.listener(|dialog, _, window, cx| dialog.close(window, cx))),
            ),
            Status::Failed(_) => {
                let retry_offer = offer.clone();
                div()
                    .relative()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(Space::S)
                    .child(
                        Button::new("update-notes", "Release Notes")
                            .on_click(move |_, _, cx| cx.open_url(&page_url)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(Space::S)
                            .child(Button::new("update-close", "Close").on_click(
                                cx.listener(|dialog, _, window, cx| dialog.dismiss(window, cx)),
                            ))
                            .when(can_install, |row| {
                                row.child(
                                    Button::new("update-retry", "Try Again")
                                        .style(ButtonStyle::Primary)
                                        .on_click(move |_, _, cx| {
                                            updater::install_offer(retry_offer.clone(), cx);
                                        }),
                                )
                            }),
                    )
            }
            _ => {
                let install_offer = offer.clone();
                let download_url = offer.page.clone();
                div()
                    .relative()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(Space::S)
                    .child(
                        Button::new("update-notes", "Release Notes")
                            .on_click(move |_, _, cx| cx.open_url(&page_url)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(Space::S)
                            .child(Button::new("update-later", "Not Now").on_click(
                                cx.listener(|dialog, _, window, cx| dialog.dismiss(window, cx)),
                            ))
                            .child(if can_install {
                                Button::new("update-install", "Install & Restart")
                                    .style(ButtonStyle::Primary)
                                    .on_click(move |_, _, cx| {
                                        updater::install_offer(install_offer.clone(), cx);
                                    })
                            } else {
                                Button::new("update-download", "Download…")
                                    .style(ButtonStyle::Primary)
                                    .on_click(cx.listener(move |dialog, _, window, cx| {
                                        cx.open_url(&download_url);
                                        dialog.dismiss(window, cx);
                                    }))
                            }),
                    )
            }
        };

        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(title.clone())
            .aria_description(detail.clone())
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(px(440.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(glass_surface(Glass::Card, theme))
            .child(
                div()
                    .relative()
                    .text_size(large.size)
                    .line_height(large.line_height)
                    .font_weight(large.weight)
                    .child(title),
            )
            .child(
                div()
                    .relative()
                    .text_size(body.size)
                    .line_height(px(18.))
                    .text_color(theme.colors.text_secondary)
                    .child(detail),
            )
            .children(progress.map(|percent| {
                div()
                    .relative()
                    .w_full()
                    .h(px(6.))
                    .rounded_full()
                    .bg(theme.colors.fill_strong)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(f32::from(percent) / 100.))
                            .rounded_full()
                            .bg(theme.colors.accent),
                    )
            }))
            .child(footer)
    }
}

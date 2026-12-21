//! The full-screen player (NativeMacFullPlayer): the cover, the song and its controls beside the
//! lyrics or Up Next, dark over the song's own artwork. It covers the window and everything in it.

use std::time::Duration;

use goosic_gpui::state::{ShellState, Words};
use goosic_gpui::web_host::protocol::Rating;
use goosic_gpui_kit::{
    glass_surface, picture, themed, Glass, Icon, IconButton, Size, Slider, Space, Theme,
};
use gpui::{
    div, prelude::*, px, rgb, Context, Entity, FocusHandle, FontWeight, Pixels, Subscription,
    Window,
};

use crate::backdrop::Backdrop;
use crate::frame;
use crate::lyrics_view::LyricsView;
use crate::menus::Kind;
use crate::page::{cover, Choice, OnChoose};
use crate::player::Player;
use crate::player_bar::{now_playing, timeline, transport, volume_icon, Transport};
use crate::queue_panel::QueuePanel;
use crate::shell::Panel;

/// Below this the lyrics take the cover's place instead of standing beside it.
const SIDE_BY_SIDE: Pixels = px(860.);

pub struct FullPlayer {
    state: Entity<ShellState>,
    player: Entity<Player>,
    lyrics: Entity<LyricsView>,
    queue: Entity<QueuePanel>,
    pane: Option<Panel>,
    volume_open: bool,
    backdrop: Backdrop,
    choose: OnChoose,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl FullPlayer {
    pub fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        choose: OnChoose,
        cx: &mut Context<Self>,
    ) -> Self {
        let lyrics = cx.new(|cx| LyricsView::new(state.clone(), player.clone(), true, cx));
        let queue = cx.new(|_| QueuePanel::new(state.clone(), choose.clone()));
        let subscriptions = [
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&player, |_, _, cx| cx.notify()),
        ];
        Self {
            state,
            player,
            lyrics,
            queue,
            pane: Some(Panel::Lyrics),
            volume_open: false,
            backdrop: Backdrop::default(),
            choose,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    pub fn toggle(&mut self, pane: Panel, cx: &mut Context<Self>) {
        if pane == Panel::Lyrics && self.missing(cx) {
            self.state.update(cx, |state, cx| {
                state.say("Lyrics are not available for this song.");
                cx.notify();
            });
            self.pane = None;
        } else {
            self.pane = (self.pane != Some(pane)).then_some(pane);
        }
        match self.pane {
            Some(Panel::Lyrics) => self.lyrics.update(cx, |lyrics, cx| lyrics.follow(cx)),
            Some(Panel::UpNext) => self.queue.read(cx).show_current(cx),
            None => {}
        }
        cx.notify();
    }

    fn missing(&self, cx: &gpui::App) -> bool {
        matches!(self.state.read(cx).lyrics.words, Words::Missing)
    }

    /// The song's name with Like and More, its progress, and the buttons.
    fn controls(&self, width: Pixels, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, subtitle) = now_playing(&self.state, &self.player, cx);
        let song = self.player.read(cx).song.clone();
        let state = self.state.read(cx);
        let liked = song
            .as_ref()
            .is_some_and(|song| state.rating_of(&song.video_id) == Rating::Like);
        let like = song.filter(|_| state.signed_in()).map(|song| {
            let state = self.state.clone();
            let (icon, label) = if liked {
                (Icon::HeartFilled, "Remove from Liked Music")
            } else {
                (Icon::Heart, "Like")
            };
            IconButton::new("full-like", icon, label)
                .selected(liked)
                .on_click(move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        let _ = state.toggle_rating(&song, Rating::Like);
                        cx.notify();
                    });
                })
        });
        let more = self.choose.clone();
        div()
            .w(width)
            .flex()
            .flex_col()
            .gap(Space::L)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::S)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .line_height(px(26.))
                                    .font_weight(FontWeight::BOLD)
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .line_height(px(20.))
                                    .text_color(theme.colors.text_secondary)
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    .children(like)
                    .child(IconButton::new("full-more", Icon::More, "More").on_click(
                        move |event, window, cx| {
                            let menu = Choice::Menu(Kind::Player, event.position(), false);
                            more(menu, window, cx)
                        },
                    )),
            )
            .child(timeline(&self.player, cx).large())
            .child(
                transport(
                    &self.state,
                    &self.player,
                    Transport {
                        mode: px(22.),
                        skip: px(34.),
                        play: px(46.),
                        button: px(48.),
                        play_button: px(60.),
                    },
                    cx,
                )
                .justify_between(),
            )
    }

    fn volume(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let volume = self.player.read(cx).volume_position();
        let set = self.player.clone();
        let open = self.volume_open;
        div()
            .relative()
            .occlude()
            .flex()
            .items_center()
            .gap(Space::S)
            .rounded_full()
            .child(glass_surface(Glass::ClearCapsule, theme))
            .when(open, |capsule| {
                capsule.child(
                    div().relative().pl(Space::M).w(px(150.)).child(
                        Slider::new("full-volume-slider", "Volume", volume as f32)
                            .value_text(format!("{:.0}%", volume * 100.))
                            .on_change(move |value, _, cx| {
                                set.update(cx, |player, cx| {
                                    player.set_volume_position(value.into(), cx)
                                });
                            }),
                    ),
                )
            })
            .child(
                IconButton::new("full-volume", volume_icon(volume), "Volume")
                    .size(Size::TRANSPORT)
                    .on_click(cx.listener(|full, _, _, cx| {
                        full.volume_open = !full.volume_open;
                        cx.notify();
                    })),
            )
    }

    /// Lyrics and Up Next, the one showing as a white circle.
    fn switcher(&self, shown: Option<Panel>, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let button = |id: &'static str, pane: Panel, icon: Icon, label: &'static str| {
            let on = shown == Some(pane);
            let press = cx.listener(move |full, _, _, cx| full.toggle(pane, cx));
            let button = IconButton::new(id, icon, label)
                .size(Size::TRANSPORT)
                .on_click(press);
            let light = Theme::new(false);
            if on {
                div()
                    .rounded_full()
                    .bg(gpui::white().opacity(0.9))
                    .child(themed(light, button))
            } else {
                div().child(button)
            }
        };
        div()
            .relative()
            .occlude()
            .flex()
            .gap(Space::XXS)
            .p(px(3.))
            .rounded_full()
            .child(glass_surface(Glass::ClearCapsule, theme))
            .child(button("full-lyrics", Panel::Lyrics, Icon::Lyrics, "Lyrics"))
            .child(button("full-queue", Panel::UpNext, Icon::Queue, "Up Next"))
    }
}

impl Render for FullPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut theme = Theme::new(true);
        {
            let outer = cx.global::<Theme>();
            theme.glass_tint = outer.glass_tint;
            theme.reduce_motion = outer.reduce_motion;
            theme.reduce_transparency = outer.reduce_transparency;
            theme.increase_contrast = outer.increase_contrast;
        }
        let song = self.player.read(cx).song.clone();
        let url = song.as_ref().and_then(|song| song.thumbnail.clone());
        self.backdrop.show(url.as_deref(), window, cx);

        let view = window.viewport_size();
        let (width, height) = (view.width, view.height);
        // Lyrics nobody has leave the room to the cover.
        let pane = self
            .pane
            .filter(|pane| *pane != Panel::Lyrics || !self.missing(cx));
        let beside = width >= SIDE_BY_SIDE;
        let part = |of: Pixels, by: f32, least: f32, most: f32| {
            px((f32::from(of) * by).clamp(least, most))
        };
        let has_pane = pane.is_some();
        let gutter = part(width, if has_pane { 0.035 } else { 0.07 }, 32., 128.);
        let inset = part(width, if has_pane { 0.065 } else { 0.09 }, 32., 176.);
        let edge = (height * 0.48).min(px(576.)).min(width - inset * 2.);
        let paused = !self.player.read(cx).is_playing() && !self.player.read(cx).is_loading();
        let drawn = if paused { edge * 0.86 } else { edge };
        let art = cover(url.as_deref(), edge, window.scale_factor());
        let exit = self.choose.clone();
        let art = div()
            .size(edge)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("full-cover")
                    .role(gpui::Role::Button)
                    .aria_label("Close the full-screen player")
                    .cursor_pointer()
                    .rounded(px(12.))
                    .shadow_lg()
                    .on_click(move |_, window, cx| exit(Choice::FullPlayer, window, cx))
                    .child(picture(art, (drawn, drawn), px(12.), &theme)),
            );

        let shown = pane.map(|pane| match pane {
            Panel::Lyrics => self.lyrics.clone().into_any_element(),
            Panel::UpNext => div()
                .size_full()
                .pt(px(64.))
                .pb(px(72.))
                .child(self.queue.clone())
                .into_any_element(),
        });
        let controls = self.controls(edge.max(px(260.)), &theme, cx);
        let body = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .px(inset)
            .flex()
            .justify_center();
        let body = if beside {
            body.items_center()
                .gap(gutter)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .items_center()
                        .gap(px(24.))
                        .child(art)
                        .child(controls),
                )
                .children(shown.map(|pane| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(768.))
                        .h_full()
                        .child(pane)
                }))
        } else {
            body.flex_col()
                .items_center()
                .gap(px(24.))
                .pb(px(88.))
                .map(|column| match shown {
                    Some(pane) => column.child(div().flex_1().min_h_0().w_full().child(pane)),
                    None => column.child(art),
                })
                .child(controls)
        };
        let leave = self.choose.clone();
        let drift = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgb(0x121212))
            .children(self.backdrop.layer(gpui::black().opacity(0.42)));
        themed(
            theme.clone(),
            div()
                .id("full-player")
                .role(gpui::Role::Dialog)
                .aria_label("Full-screen player")
                .track_focus(&self.focus)
                .relative()
                .size_full()
                .overflow_hidden()
                .occlude()
                .text_color(theme.colors.text_primary)
                .child(drift)
                .child(body)
                .child(frame::drag_band("full-band", window, cx))
                .child(
                    div()
                        .absolute()
                        .top(px(12.))
                        .right(Space::L + frame::caption_width(window))
                        .flex()
                        .gap(Space::S)
                        .child(self.volume(&theme, cx))
                        .child(
                            div()
                                .relative()
                                .occlude()
                                .rounded_full()
                                .child(glass_surface(Glass::ClearCircle, &theme))
                                .child(
                                    IconButton::new(
                                        "full-close",
                                        Icon::ChevronDown,
                                        "Close the full-screen player",
                                    )
                                    .size(Size::TRANSPORT)
                                    .on_click(
                                        move |_, window, cx| leave(Choice::FullPlayer, window, cx),
                                    ),
                                ),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right(Space::XL)
                        .bottom(Space::XL)
                        .child(self.switcher(pane, &theme, cx)),
                ),
        )
    }
}

/// How long it takes to slide up from the window's foot.
pub const SLIDE: Duration = Duration::from_millis(340);

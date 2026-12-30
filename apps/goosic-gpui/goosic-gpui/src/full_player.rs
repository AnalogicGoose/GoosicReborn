//! The full-screen player. The cover sits above the controls and dissolves into its own
//! colours, beside the lyrics or Up Next. It covers the window and everything in it.

use std::time::Instant;

use goosic_gpui::state::{ShellState, Words};
use goosic_gpui::web_host::protocol::Rating;
use goosic_gpui_kit::motion::{arrive, follow, Marker, MarkerStyle};
use goosic_gpui_kit::{
    explicit_badge, glass_surface, icon, themed, Glass, Icon, IconButton, Motion, Size, Slider,
    Space, Theme,
};
use goosic_shell_support::artwork_field::Scene;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, Context, Entity, FocusHandle,
    FontWeight, Pixels, Subscription, Task, Window,
};

use crate::bleed::{over_colours, Bleed, Cut, FIELD_FRAME};
use crate::frame;
use crate::lyrics_view::LyricsView;
use crate::menus::Kind;
use crate::mini_player::Form;
use crate::page::{Choice, OnChoose};
use crate::player::Player;
use crate::player_bar::{now_playing, timeline, transport, Transport};
use serde::{Deserialize, Serialize};

use crate::preferences::Preferences;
use crate::queue_panel::QueuePanel;
use crate::shell::Panel;

mod geometry;

/// Below this the lyrics take the cover's place instead of standing beside it.
pub const SIDE_BY_SIDE: Pixels = px(860.);

/// How tall the song's name, its timeline, the buttons and the volume are together.
const CONTROLS: Pixels = px(222.);

pub struct FullPlayer {
    state: Entity<ShellState>,
    player: Entity<Player>,
    lyrics: Entity<LyricsView>,
    queue: Entity<QueuePanel>,
    pane: Option<Panel>,
    /// What the column last showed, drawn while it closes.
    last_pane: Panel,
    cover: Bleed,
    /// How long the artwork's colours have moved, in seconds, and since when they last did. They
    /// stop where they are while paused.
    drift: f64,
    drifted: Option<Instant>,
    drifts: Option<Task<()>>,
    choose: OnChoose,
    /// It fills the mini player's window, and closing it only makes that smaller.
    companion: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

/// What the full player shows beside the cover, as it is kept for the next time it opens.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FullPane {
    /// The cover alone.
    Artwork,
    #[default]
    Lyrics,
    UpNext,
}

impl FullPane {
    fn of(pane: Option<Panel>) -> Self {
        match pane {
            None => Self::Artwork,
            Some(Panel::Lyrics) => Self::Lyrics,
            Some(Panel::UpNext) => Self::UpNext,
        }
    }

    fn panel(self) -> Option<Panel> {
        match self {
            Self::Artwork => None,
            Self::Lyrics => Some(Panel::Lyrics),
            Self::UpNext => Some(Panel::UpNext),
        }
    }
}

impl FullPlayer {
    pub fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        choose: OnChoose,
        cx: &mut Context<Self>,
    ) -> Self {
        let lyrics = cx.new(|cx| LyricsView::new(state.clone(), player.clone(), true, cx));
        let queue = cx.new(|_| QueuePanel::new(state.clone(), choose.clone()).immersive());
        let subscriptions = [
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&player, |_, _, cx| cx.notify()),
        ];
        let pane = Preferences::get(cx).full_player_pane.panel();
        Self {
            state,
            player,
            lyrics,
            queue,
            pane,
            last_pane: pane.unwrap_or(Panel::Lyrics),
            cover: Bleed::default(),
            drift: 0.,
            drifted: None,
            drifts: None,
            choose,
            companion: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// The one in the window of its own, which opens for its lyrics.
    pub fn companion(mut self) -> Self {
        self.companion = true;
        self.pane = Some(Panel::Lyrics);
        self.last_pane = Panel::Lyrics;
        self
    }

    /// Lets the cover go once the player has left the window.
    pub fn rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cover.rest(window, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// What Up Next is open in here, for the keys typed at it.
    pub fn open_queue(&self) -> Option<Entity<QueuePanel>> {
        (self.pane == Some(Panel::UpNext)).then(|| self.queue.clone())
    }

    pub fn toggle(&mut self, pane: Panel, cx: &mut Context<Self>) {
        if pane == Panel::Lyrics && self.missing(cx) {
            self.state.update(cx, |state, cx| {
                state.say("Lyrics are not available for this song.");
                cx.notify();
            });
            self.set_pane(None, cx);
        } else {
            self.set_pane((self.pane != Some(pane)).then_some(pane), cx);
            // The next time it opens, it opens as it was left. The other window has its own.
            if !self.companion {
                let left = FullPane::of(self.pane);
                Preferences::change(cx, |kept| kept.full_player_pane = left);
            }
        }
    }

    fn set_pane(&mut self, pane: Option<Panel>, cx: &mut Context<Self>) {
        if self.pane == pane {
            return;
        }
        self.pane = pane;
        match self.pane {
            Some(Panel::Lyrics) => self.lyrics.update(cx, |lyrics, cx| lyrics.follow(cx)),
            Some(Panel::UpNext) => self.queue.read(cx).show_current(cx),
            None => {}
        }
        cx.notify();
    }

    /// Moves the colours on, and says whether they are moving. A window that is not drawn asks for
    /// no more.
    fn wander(&mut self, still: bool, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        if still || !self.player.read(cx).is_playing() {
            (self.drifted, self.drifts) = (None, None);
            return false;
        }
        let since = self.drifted.replace(now);
        let passed = since.map_or(0., |since| now.duration_since(since).as_secs_f64());
        self.drift += passed.min(0.1);
        self.drifts = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIELD_FRAME).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
        true
    }

    fn missing(&self, cx: &gpui::App) -> bool {
        matches!(
            self.state.read(cx).lyrics.words,
            Words::Missing | Words::Off
        )
    }

    /// The song's name with Like and More, its progress, and the buttons.
    fn controls(&self, width: Pixels, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, subtitle) = now_playing(&self.state, &self.player, cx);
        let song = self.player.read(cx).song.as_ref();
        let explicit = song.is_some_and(|song| song.explicit);
        let state = self.state.read(cx);
        let liked = song.is_some_and(|song| state.rating_of(&song.video_id) == Rating::Like);
        let like = song.filter(|_| state.signed_in()).cloned().map(|song| {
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
            .h(CONTROLS)
            .flex()
            .flex_col()
            .justify_between()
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
                                    .flex()
                                    .items_center()
                                    .gap(px(7.))
                                    .text_size(px(20.))
                                    .line_height(px(26.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(div().min_w_0().truncate().child(title))
                                    .when(explicit, |line| {
                                        line.child(explicit_badge(
                                            gpui::white().opacity(0.8),
                                            gpui::black().opacity(0.7),
                                        ))
                                    }),
                            )
                            .when(!subtitle.is_empty(), |words| {
                                words.child(
                                    div()
                                        .text_size(px(15.))
                                        .line_height(px(20.))
                                        .text_color(theme.colors.text_secondary)
                                        .truncate()
                                        .child(subtitle),
                                )
                            }),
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
                        quiet_modes: false,
                    },
                    cx,
                )
                .justify_between(),
            )
            .child(self.volume(theme, cx))
    }

    /// The volume between its two speakers.
    fn volume(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let volume = self.player.read(cx).volume_position();
        let set = self.player.clone();
        let speaker = |which: Icon| {
            icon(which)
                .size(px(15.))
                .flex_none()
                .text_color(theme.colors.text_secondary)
        };
        div()
            .flex()
            .items_center()
            .gap(Space::M)
            .child(speaker(if volume <= 0. {
                Icon::VolumeOff
            } else {
                Icon::VolumeLow
            }))
            .child(
                div().flex_1().min_w_0().child(
                    Slider::new("full-volume-slider", "Volume", volume as f32)
                        .seek()
                        .value_text(format!("{:.0}%", volume * 100.))
                        .on_change(move |value, _, cx| {
                            set.update(cx, |player, cx| {
                                player.set_volume_position(value.into(), cx)
                            });
                        }),
                ),
            )
            .child(speaker(Icon::VolumeHigh))
    }

    /// Lyrics and Up Next, the one showing as a white circle.
    fn switcher(&self, shown: Option<Panel>, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let marker = Marker::default();
        let circle = MarkerStyle {
            color: gpui::white().opacity(0.9),
            radius: Size::TRANSPORT / 2.,
            shadow: Vec::new(),
        };
        let button = |id: &'static str, pane: Panel, icon: Icon, label: &'static str| {
            let on = shown == Some(pane);
            let press = cx.listener(move |full, _, _, cx| full.toggle(pane, cx));
            let button = IconButton::new(id, icon, label)
                .size(Size::TRANSPORT)
                .selected(on)
                .on_click(press);
            let mut control_theme = if on {
                theme.with_appearance(false)
            } else {
                theme.clone()
            };
            // The travelling marker is the only selection fill, including while a previous
            // toggle fades out. Preserve the button's pressed state and accessibility options.
            control_theme.colors.selection = control_theme.colors.selection.opacity(0.);
            div()
                .relative()
                .when(on, |button| button.child(marker.here()))
                .child(themed(control_theme, button))
        };
        div()
            .relative()
            .occlude()
            .flex()
            .gap(Space::XXS)
            .p(px(3.))
            .rounded_full()
            .child(glass_surface(Glass::ClearCapsule, theme))
            .child(marker.track("full-switcher", circle))
            .child(button("full-lyrics", Panel::Lyrics, Icon::Lyrics, "Lyrics"))
            .child(button("full-queue", Panel::UpNext, Icon::Queue, "Up Next"))
    }
}

impl Render for FullPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = over_colours(cx.global::<Theme>());
        let (url, request) = {
            let player = self.player.read(cx);
            // Each animated frame needs only the artwork URL, not a copy of the track.
            (
                player.song.as_ref().and_then(|song| song.thumbnail.clone()),
                player.artwork_request(),
            )
        };
        let scope = crate::artwork::visual_scope(self.state.read(cx));
        let allowed = self.cover.context(
            scope,
            crate::artwork_attempt::Request::Track(request),
            window,
            cx,
        );
        let url = url.filter(|_| allowed);
        self.cover.show(
            url.as_deref(),
            Cut::Edges,
            |full| &mut full.cover,
            window,
            cx,
        );
        let still = theme.reduce_motion || theme.performance || !window.is_window_active();
        let moving = self.wander(still || !self.cover.has_motion(), cx);

        let view = window.viewport_size();
        let (width, height) = (view.width, view.height);
        // Lyrics nobody has leave the room to the cover.
        let pane = self
            .pane
            .filter(|pane| *pane != Panel::Lyrics || !self.missing(cx));
        let beside = width >= SIDE_BY_SIDE;
        self.last_pane = pane.unwrap_or(self.last_pane);
        // The column opens beside the cover, which moves over for it.
        let opened = follow(
            "full-pane-opens",
            if pane.is_some() { 1. } else { 0. },
            Motion::PanelSwap,
            window,
            cx,
        );
        let layout = geometry::arrange(
            f32::from(width).into(),
            f32::from(height).into(),
            self.cover.aspect(),
            f32::from(CONTROLS).into(),
            if beside { opened.into() } else { 0. },
        );
        let at = layout.split;
        let place = |of: f64| px(of as f32);

        let shown = (opened > 0.)
            .then_some(self.last_pane)
            .map(|pane| match pane {
                Panel::Lyrics => arrive("full-pane-lyrics", px(0.), self.lyrics.clone()).fills(),
                Panel::UpNext => arrive(
                    "full-pane-queue",
                    px(0.),
                    div()
                        .size_full()
                        .pt(px(64.))
                        .pb(px(72.))
                        .child(self.queue.clone()),
                )
                .fills(),
            });
        let whole = || div().absolute().top_0().left_0().size_full();
        let exit = self.choose.clone();
        let (controls_x, controls_y, column) = (
            place(layout.controls_x),
            place(layout.controls_y),
            place(layout.controls_width),
        );
        let cover = layout.cover;
        // A narrow window has room for the words or the cover.
        let cover_shown = if beside { 1. } else { 1. - opened };
        let art = (cover_shown > 0.).then(|| {
            let size = (place(cover.width), place(cover.height));
            div()
                .id("full-cover")
                .debug_selector(|| "full-cover".into())
                .absolute()
                .top(place(cover.y))
                .left(place(cover.x))
                .opacity(cover_shown)
                .when(!self.companion, |cover| {
                    cover
                        .role(gpui::Role::Button)
                        .aria_label("Close the full-screen player")
                        .cursor_pointer()
                        .on_click(move |_, window, cx| exit(Choice::FullPlayer, window, cx))
                })
                .child(self.cover.picture(size))
        });
        // What the controls stand on, whatever the cover's foot looks like.
        let shade = whole().bg(linear_gradient(
            180.,
            linear_color_stop(gpui::black().opacity(0.), 0.45),
            linear_color_stop(gpui::black().opacity(0.4), 1.),
        ));
        let controls = self.controls(column, &theme, cx);
        // Where the darkening for the words begins: past the cover by as much as there is before
        // it, so both of its sides look alike.
        let beyond = cover.x + cover.width;
        let margin = cover.x.clamp(0., (at.pane_x - beyond).max(0.) / 2.);
        let clear = beyond + margin;
        let body = whole()
            .children(art)
            .child(shade)
            // Darken the moving colours gradually behind the words or queue, without a divider.
            .when(beside && opened > 0., |body| {
                let part = |of: f64| (of / f64::from(f32::from(width))) as f32;
                let pane = part(at.pane_x);
                body.child(whole().bg(linear_gradient(
                    90.,
                    linear_color_stop(gpui::black().opacity(0.), part(clear).min(pane)),
                    linear_color_stop(gpui::black().opacity(0.32 * opened), pane + 0.06),
                )))
            })
            .children(shown.map(|pane| {
                let pane = div()
                    .debug_selector(|| "full-listening-pane".into())
                    .absolute()
                    .opacity(opened)
                    .child(pane);
                if beside {
                    // The words keep their full width as the column opens, so no line wraps on
                    // the way.
                    pane.top_0()
                        .h_full()
                        .left(place(at.pane_x) + px(48.) * (1. - opened))
                        .w(place(at.pane_width))
                } else {
                    pane.top_0()
                        .left(Space::XL)
                        .right(Space::XL)
                        .h(controls_y - Space::L)
                }
            }))
            .child(
                div()
                    .debug_selector(|| "full-transport-column".into())
                    .absolute()
                    .left(controls_x)
                    .top(controls_y)
                    .occlude()
                    .child(controls),
            );
        let leave = self.choose.clone();
        let companion = self.companion;
        let (label, filled) = if companion {
            ("Smaller player", window.is_maximized())
        } else {
            ("Close the full-screen player", false)
        };
        let fill = companion.then(|| {
            let (icon, label) = if filled {
                (Icon::WindowRestore, "Restore size")
            } else {
                (Icon::WindowMaximize, "Fill the screen")
            };
            IconButton::new("full-fill", icon, label)
                .size(Size::TRANSPORT)
                .on_click(|_, window, _| window.zoom_window())
        });
        let scene = Scene {
            width: f32::from(width).into(),
            height: f32::from(height).into(),
            cover,
            // Spread the border colours a full column beyond the image, under the pane.
            continues: at.cover_width,
            // They come in from past the window as their column opens.
            words_x: Some(if beside && opened > 0. {
                at.pane_x + (1. - f64::from(opened)) * f64::from(f32::from(width))
            } else {
                2. * f64::from(f32::from(width))
            }),
            controls_y: f32::from(controls_y).into(),
            strength: cover_shown.into(),
            seconds: self.drift,
        };
        // A panel on its way moves the cover, and the colours with it.
        let moving = moving && (opened == 0. || opened == 1.);
        let drift = whole()
            .bg(rgb(0x121212))
            .children(self.cover.field(scene, moving, window, cx));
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
                        .child(
                            div()
                                .relative()
                                .occlude()
                                .flex()
                                .rounded_full()
                                .child(glass_surface(
                                    if companion {
                                        Glass::ClearCapsule
                                    } else {
                                        Glass::ClearCircle
                                    },
                                    &theme,
                                ))
                                .children(fill)
                                .child(
                                    IconButton::new("full-close", Icon::ChevronDown, label)
                                        .size(Size::TRANSPORT)
                                        .on_click(move |_, window, cx| {
                                            let choice = if companion {
                                                Choice::MiniForm(Form::Cover)
                                            } else {
                                                Choice::FullPlayer
                                            };
                                            leave(choice, window, cx)
                                        }),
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

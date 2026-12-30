//! The full-screen player. The cover stands above the controls and carries on past its own edges
//! until the whole window is one picture, with the lyrics or Up Next beside it. It covers the
//! window and everything in it.

use std::time::{Duration, Instant};

use goosic_gpui::state::{ShellState, Words};
use goosic_gpui::web_host::protocol::Rating;
use goosic_gpui_kit::motion::{arrive, follow, trade, Marker, MarkerStyle};
use goosic_gpui_kit::{
    explicit_badge, glass_surface, icon, themed, Glass, Icon, IconButton, Motion, Origin, Size,
    Slider, Space, Theme,
};
use goosic_shell_support::artwork_field::{Reads, Scene};
use goosic_shell_support::immersive;
use gpui::{
    div, prelude::*, px, rgb, Context, Entity, FocusHandle, FontWeight, Pixels, Subscription, Task,
    Window,
};

use crate::bleed::{over_colours, Bleed, Cut, FIELD_FRAME};
use crate::frame;
use crate::lyrics_view::LyricsView;
use crate::menus::Kind;
use crate::mini_player::Form;
use crate::page::{Choice, OnChoose};
use crate::player::Player;
use crate::player_bar::{now_playing, timeline, transport, volume_icon, Transport};
use serde::{Deserialize, Serialize};

use crate::preferences::Preferences;
use crate::queue_panel::QueuePanel;
use crate::shell::Panel;

/// Below this the lyrics take the cover's place instead of standing beside it.
pub const SIDE_BY_SIDE: Pixels = px(860.);

/// How tall the song's name, its timeline and the buttons are together.
const CONTROLS: Pixels = px(168.);
/// The switch between lyrics and Up Next, from end to end.
pub const SWITCH: Pixels = px(76.);
/// The buttons in the capsules at the window's head, and Like and More.
const SMALL: Pixels = px(30.);
/// What the capsules are from the window's top edge, level with the Mac's window buttons.
const HEAD: Pixels = px(8.);
/// Where the first of them begins on the Mac, after those buttons.
const AFTER_LIGHTS: Pixels = px(88.);

pub struct FullPlayer {
    state: Entity<ShellState>,
    player: Entity<Player>,
    lyrics: Entity<LyricsView>,
    queue: Entity<QueuePanel>,
    pane: Option<Panel>,
    /// What the column last showed, drawn while it closes.
    last_pane: Panel,
    /// See [`FullPlayer::has_lyrics`].
    lyrics_shown: bool,
    /// The song without lyrics that they were asked for all the same.
    insists: Option<String>,
    cover: Bleed,
    /// How long the artwork's colours have moved, in seconds, and since when they last did. They
    /// stop where they are while paused.
    drift: f64,
    drifted: Option<Instant>,
    /// How much they are stirred by one song giving way to the next, from 0 to 1.
    stirred: f64,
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
            lyrics_shown: true,
            insists: None,
            cover: Bleed::default(),
            drift: 0.,
            drifted: None,
            stirred: 0.,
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
        let lyrics = pane == Panel::Lyrics;
        let hidden = lyrics && !self.lyrics_shown;
        if lyrics && (self.pane != Some(pane) || hidden) && self.state.read(cx).has_no_lyrics() {
            // Asked for by hand, the pane opens and says what it finds, and it looks once more.
            self.insists = self.state.read(cx).lyrics.video_id.clone();
            self.lyrics_shown = true;
            self.set_pane(Some(pane), cx);
            self.state.update(cx, |state, cx| {
                state.load_lyrics(true);
                cx.notify();
            });
            cx.notify();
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
        let turns = self.cover.turns();
        // The next song may still be loading while its cover comes in.
        if still || !(turns || self.player.read(cx).is_playing()) {
            (self.drifted, self.drifts) = (None, None);
            self.stirred = 0.;
            return false;
        }
        let since = self.drifted.replace(now);
        let passed = since.map_or(0., |since| now.duration_since(since).as_secs_f64());
        let passed = passed.min(0.1);
        // They quicken as the covers change, and take longer to calm down.
        let (to, takes) = if turns { (1., 0.35) } else { (0., 1.6) };
        self.stirred += (to - self.stirred) * (1. - (-passed / takes).exp());
        self.drift += passed * (1. + STIRS * self.stirred);
        self.drifts = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIELD_FRAME).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
        true
    }

    /// Whether the pane has room for lyrics: a song that has none leaves it to the cover, unless
    /// they were asked for by hand. While they are looked for it stays as it is, so nothing opens
    /// only to close again.
    fn has_lyrics(&mut self, cx: &mut Context<Self>) -> bool {
        let state = self.state.read(cx);
        let behind = state.lyrics_are_behind();
        if state.has_no_lyrics() {
            self.lyrics_shown = self.insists.is_some() && self.insists == state.lyrics.video_id;
        } else if !behind && matches!(state.lyrics.words, Words::Found(_) | Words::Failed) {
            self.lyrics_shown = true;
        }
        // Hidden, the lyrics cannot ask for themselves.
        if behind && !self.lyrics_shown && self.pane == Some(Panel::Lyrics) {
            let state = self.state.clone();
            cx.defer(move |cx| {
                state.update(cx, |state, cx| {
                    state.load_lyrics(false);
                    cx.notify();
                })
            });
        }
        self.lyrics_shown
    }

    /// The song's name with Like and More, its progress, and the buttons.
    fn controls(
        &self,
        width: Pixels,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
                .size(SMALL)
                .selected(liked)
                .on_click(move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        let _ = state.toggle_rating(&song, Rating::Like);
                        cx.notify();
                    });
                })
        });
        let more = self.choose.clone();
        let origin = Origin::default();
        // The next song's words rise as the last one's go, the artist's just behind the name.
        let name = trade(
            "full-title",
            (title, explicit),
            Duration::ZERO,
            |(title, explicit)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(px(20.))
                    .line_height(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .child(div().min_w_0().truncate().child(title.clone()))
                    .when(*explicit, |line| {
                        line.child(explicit_badge(
                            gpui::white().opacity(0.8),
                            gpui::black().opacity(0.7),
                        ))
                    })
                    .into_any_element()
            },
            window,
            cx,
        );
        let color = theme.colors.text_secondary;
        let by = trade(
            "full-subtitle",
            subtitle,
            Duration::from_millis(60),
            move |subtitle| {
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .text_color(color)
                    .truncate()
                    .child(subtitle.clone())
                    .into_any_element()
            },
            window,
            cx,
        );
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
                            .child(name)
                            .child(by),
                    )
                    .children(like.map(|like| circle(like, theme)))
                    .child(circle(
                        IconButton::new("full-more", Icon::More, "More")
                            .size(SMALL)
                            .origin(&origin)
                            .on_click(move |event, window, cx| {
                                let menu = Choice::Menu(
                                    Kind::Player,
                                    origin.spot(event.position()),
                                    false,
                                );
                                more(menu, window, cx)
                            }),
                        theme,
                    )),
            )
            .child(timeline(&self.player, cx).large())
            .child(
                transport(
                    &self.state,
                    &self.player,
                    Transport {
                        mode: px(20.),
                        skip: px(32.),
                        play: px(42.),
                        button: px(48.),
                        play_button: px(60.),
                        quiet_modes: false,
                    },
                    cx,
                )
                .justify_between(),
            )
    }

    /// The volume and its speaker, in a capsule at the window's head.
    fn volume(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let volume = self.player.read(cx).volume_position();
        let set = self.player.clone();
        div()
            .relative()
            .occlude()
            .flex()
            .items_center()
            .gap(Space::S)
            .h(SMALL + px(6.))
            .pl(Space::M)
            .pr(Space::M)
            .rounded_full()
            .bg(gpui::black().opacity(DIMMED))
            .child(glass_surface(Glass::ClearCapsule, theme))
            .child(
                div().relative().w(Size::PLAYER_VOLUME_SLIDER).child(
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
            .child(
                icon(volume_icon(volume))
                    .size(px(18.))
                    .flex_none()
                    .text_color(theme.colors.text_primary),
            )
    }

    /// Close and the mini player, or what the window of its own has instead of them.
    fn ways_out(&self, theme: &Theme, window: &Window) -> impl IntoElement {
        let button = |id, icon, label: &'static str, choice: fn() -> Choice| {
            let leave = self.choose.clone();
            IconButton::new(id, icon, label)
                .size(SMALL)
                .on_click(move |_, window, cx| leave(choice(), window, cx))
        };
        let (first, second) = if self.companion {
            let (icon, label) = if window.is_maximized() {
                (Icon::WindowRestore, "Restore size")
            } else {
                (Icon::WindowMaximize, "Fill the screen")
            };
            (
                button("full-close", Icon::ChevronDown, "Smaller player", || {
                    Choice::MiniForm(Form::Cover)
                }),
                IconButton::new("full-fill", icon, label)
                    .size(SMALL)
                    .on_click(|_, window, _| window.zoom_window()),
            )
        } else {
            (
                button(
                    "full-close",
                    Icon::Close,
                    "Close the full-screen player",
                    || Choice::FullPlayer,
                ),
                button("full-mini", Icon::MiniPlayer, "Mini player", || {
                    Choice::MiniPlayer
                }),
            )
        };
        div()
            .relative()
            .occlude()
            .flex()
            .gap(Space::XXS)
            .p(px(3.))
            .rounded_full()
            .bg(gpui::black().opacity(DIMMED))
            .child(glass_surface(Glass::ClearCapsule, theme))
            .child(first)
            .child(second)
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

/// The theme for words that the cover's colour falls on: white with a little of it.
fn lit_by(cover: gpui::Hsla, theme: &Theme) -> Theme {
    let mut theme = theme.clone();
    if !theme.increase_contrast {
        theme.colors.text_primary = gpui::Hsla {
            l: 0.94,
            a: 1.,
            ..cover
        };
    }
    theme
}

/// How much faster the colours move while one song gives way to the next.
const STIRS: f64 = 5.;

/// How much the clear glass at the window's head is dimmed. It lies on the cover's own light, and
/// white on a white cover could not be seen.
const DIMMED: f32 = 0.36;

/// A button on clear glass of its own.
fn circle(button: IconButton, theme: &Theme) -> gpui::Div {
    div()
        .relative()
        .flex_none()
        .occlude()
        .rounded_full()
        .child(glass_surface(Glass::ClearCircle, theme))
        .child(button)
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
        let lyrics = self.has_lyrics(cx);
        let pane = self.pane.filter(|pane| *pane != Panel::Lyrics || lyrics);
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
        // After a square cover a video's widens the group under it, which moves there.
        let aspect = follow(
            "full-cover-widens",
            self.cover.aspect() as f32,
            Motion::PanelSwap,
            window,
            cx,
        );
        let at = immersive::stage(
            f32::from(width).into(),
            f32::from(height).into(),
            aspect.into(),
            f32::from(CONTROLS).into(),
            if beside { opened.into() } else { 0. },
        );
        let place = |of: f64| px(of as f32);

        let shown = (opened > 0.)
            .then_some(self.last_pane)
            .map(|pane| match pane {
                Panel::Lyrics => {
                    let lit = lit_by(self.cover.tint(gpui::white()), &theme);
                    let words = themed(lit, self.lyrics.clone());
                    arrive("full-pane-lyrics", px(0.), words).fills()
                }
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
            place(at.controls_x),
            place(at.controls_y),
            place(at.controls_width),
        );
        let cover = at.cover;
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
        let controls = self.controls(column, &theme, window, cx);
        let body = whole()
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
        let scene = Scene {
            width: f32::from(width).into(),
            height: f32::from(height).into(),
            cover,
            continues: cover.width.min(cover.height),
            // They come in from past the window as their column opens.
            words_x: Some(if beside && opened > 0. {
                at.pane_x + (1. - f64::from(opened)) * f64::from(f32::from(width))
            } else {
                2. * f64::from(f32::from(width))
            }),
            controls_y: f32::from(controls_y).into(),
            plain: false,
            strength: cover_shown.into(),
            seconds: self.drift,
        };
        // A panel on its way moves the cover, and the colours with it.
        let moving = moving && (opened == 0. || opened == 1.);
        let drift = whole()
            .bg(rgb(0x121212))
            .children(self.cover.field(scene, moving, window, cx));
        // One shade over the cover and its colours, so that they stay one picture.
        let shade = self
            .cover
            .shade(scene, Reads::stage(scene.width), window, cx);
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
                .children(art)
                .children(shade)
                .child(body)
                .child(frame::drag_band("full-band", window, cx))
                .child(
                    div()
                        .absolute()
                        .top(HEAD)
                        .left(if cfg!(target_os = "macos") && !window.is_fullscreen() {
                            AFTER_LIGHTS
                        } else {
                            Space::L
                        })
                        .child(self.ways_out(&theme, window)),
                )
                .child(
                    div()
                        .absolute()
                        .top(HEAD)
                        .right(Space::L + frame::caption_width(window))
                        .child(self.volume(&theme, cx)),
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

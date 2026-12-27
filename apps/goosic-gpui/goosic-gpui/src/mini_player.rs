//! The mini player: a small window of its own that keeps above the others (NativeMacMiniPlayer).
//! It has two forms. The large one is the cover from edge to edge: pointing at it melts its foot
//! into its own colours, and the song's name and the controls stand on them. The small one is a
//! card the desktop shows through, where pointing swaps the cover and the name for the controls.
//! Lyrics and Up Next open under either.
//!
//! It plays nothing itself. The main window's player does, and this asks for what it can do.

use std::time::{Duration, Instant};

use goosic_gpui::state::ShellState;
use goosic_gpui::web_host::protocol::Rating;
use goosic_gpui_kit::motion::{appear, arrive, follow, Marker, MarkerStyle};
use goosic_gpui_kit::{
    artwork, focus_navigation, glass_surface, icon, set_see_through, song_has_focus, themed,
    Artwork, ButtonStyle, Glass, Icon, IconButton, Motion, Radius, Size, Slider, Space, Switch,
    TextRole, Theme,
};
use goosic_shell_support::artwork_field::Scene;
use goosic_shell_support::immersive;
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, Context, Corners,
    Decorations, Entity, FocusHandle, FontWeight, Hsla, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, Pixels, SharedString, Subscription, Task, Window,
    WindowBackgroundAppearance,
};

use crate::bleed::{over_colours, Bleed, Cut, Veil, FIELD_FRAME};
use crate::covers::Covers;
use crate::frame;
use crate::lyrics_view::LyricsView;
use crate::menus::{Kind, Menus};
use crate::page::{track_cover, Choice, OnChoose};
use crate::player::Player;
use crate::player_bar::{now_playing, timeline, transport, volume_icon, Transport};
use crate::preferences::{Kept, Preferences};
use crate::queue_panel::QueuePanel;
use crate::shell::Panel;
use crate::shortcuts::shortcut;

const EXPANDED: Pixels = px(560.);
const COVER: Pixels = px(40.);
/// More's circle, and the buttons and glyphs in the capsule beside it.
const CIRCLE: Pixels = px(34.);
const BUTTON: Pixels = px(32.);
const GLYPH: Pixels = px(18.);
const CAPSULE_PADDING: Pixels = px(2.);
/// The Mac's window buttons stand at the leading edge, and the controls at the trailing one. On
/// Windows and Linux it is the other way about.
const MAC: bool = cfg!(target_os = "macos");
/// The room the Mac's three window buttons take.
const LIGHTS: Pixels = px(60.);
/// How long the controls stay once the pointer has left.
const LINGER: Duration = Duration::from_millis(350);
/// The card's corners, where the system does not round its windows.
const CORNER: Pixels = px(14.);

/// The large form is a square when it opens, and this much taller with a pane under the cover.
const LARGE: Pixels = Size::MINI_PLAYER_WIDTH;
const LARGE_PANE: Pixels = px(400.);
/// Below this height there is no room for the controls on the cover, and it is drawn as the card.
const LEAST_LARGE: Pixels = px(240.);
/// What the pane keeps, and the least the cover does, in a window that is short of both.
const LEAST_PANE: Pixels = px(200.);
const LEAST_COVER: Pixels = px(200.);
/// The room round what stands on the cover.
const INSET: Pixels = px(14.);
/// How far the colours cover the cover's foot under the controls.
const HOVERED: f32 = 0.55;

/// How large the window opens.
pub fn opening_size(large: bool) -> gpui::Size<Pixels> {
    gpui::size(Size::MINI_PLAYER_WIDTH, resting_height(large, false))
}

fn resting_height(large: bool, pane: bool) -> Pixels {
    match (large, pane) {
        (true, false) => LARGE,
        (true, true) => LARGE + LARGE_PANE,
        (false, false) => Size::MINI_PLAYER_HEIGHT,
        (false, true) => EXPANDED,
    }
}

/// How much of a large window the cover has.
fn cover_height(window: gpui::Size<Pixels>, pane: bool) -> Pixels {
    if pane {
        window
            .width
            .min(window.height - LEAST_PANE)
            .max(LEAST_COVER)
            .min(window.height)
    } else {
        window.height
    }
}

/// The pane changes independently of the window. Only opening or closing it
/// asks the OS to resize it; swapping its content leaves a manually resized window alone.
fn toggle_pane(
    current: Option<Panel>,
    pane: Panel,
    large: bool,
) -> (Option<Panel>, Option<Pixels>) {
    let next = (current != Some(pane)).then_some(pane);
    let height =
        (current.is_some() != next.is_some()).then(|| resting_height(large, next.is_some()));
    (next, height)
}

pub struct MiniPlayer {
    state: Entity<ShellState>,
    player: Entity<Player>,
    lyrics: Entity<LyricsView>,
    queue: Entity<QueuePanel>,
    menus: Entity<Menus>,
    pane: Option<Panel>,
    volume_open: bool,
    hovered: bool,
    /// The moment the controls stay after the pointer has left.
    leaving: Option<Task<()>>,
    /// What the window was last asked to show behind the card.
    appearance: Option<WindowBackgroundAppearance>,
    /// Which form the window was last sized for.
    large: bool,
    cover: Bleed,
    /// How long the cover's colours have moved, in seconds, and since when they last did.
    drift: f64,
    drifted: Option<Instant>,
    drifts: Option<Task<()>>,
    choose: OnChoose,
    focus: FocusHandle,
    _subscriptions: [Subscription; 5],
}

impl MiniPlayer {
    /// `choose` answers in the main window all but a menu, which opens in this one.
    pub fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        choose: OnChoose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let menus =
            cx.new(|cx| Menus::new(state.clone(), player.clone(), choose.clone(), cx).mini());
        let choose: OnChoose = {
            let (menus, main) = (menus.clone(), choose);
            std::rc::Rc::new(move |choice, window, cx| match choice {
                Choice::Menu(kind, at, above) => {
                    menus.update(cx, |menus, cx| menus.open(kind, at, above, window, cx))
                }
                Choice::ShowMain => {
                    main(Choice::ShowMain, window, cx);
                    window.remove_window();
                }
                other => main(other, window, cx),
            })
        };
        let lyrics = cx.new(|cx| LyricsView::new(state.clone(), player.clone(), false, cx));
        let queue = cx.new(|_| QueuePanel::new(state.clone(), choose.clone()));
        let subscriptions = [
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&player, |_, _, cx| cx.notify()),
            // A song removed from Up Next, or a pane that closed, had the keyboard.
            cx.on_focus_lost(window, |mini, window, cx| window.focus(&mini.focus, cx)),
            cx.observe_global_in::<Kept>(window, |mini, window, cx| {
                let large = Preferences::get(cx).mini_large_artwork;
                if std::mem::replace(&mut mini.large, large) != large {
                    let height = resting_height(large, mini.pane.is_some());
                    window.resize(gpui::size(window.viewport_size().width, height));
                    cx.notify();
                }
            }),
            cx.observe_window_activation(window, |mini, window, cx| {
                if !window.is_window_active() {
                    mini.menus
                        .update(cx, |menus, cx| menus.leave_with(window, cx));
                }
            }),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            state,
            player,
            lyrics,
            queue,
            menus,
            pane: None,
            volume_open: false,
            hovered: false,
            leaving: None,
            appearance: None,
            large: Preferences::get(cx).mini_large_artwork,
            cover: Bleed::default(),
            drift: 0.,
            drifted: None,
            drifts: None,
            choose,
            focus,
            _subscriptions: subscriptions,
        }
    }

    fn toggle(&mut self, pane: Panel, window: &mut Window, cx: &mut Context<Self>) {
        let (next, height) = toggle_pane(self.pane, pane, self.large);
        self.pane = next;
        match self.pane {
            Some(Panel::Lyrics) => {
                self.lyrics.update(cx, |lyrics, cx| lyrics.follow(cx));
                self.state.update(cx, |state, cx| {
                    state.load_lyrics(false);
                    cx.notify();
                });
            }
            Some(Panel::UpNext) => self.queue.read(cx).show_current(cx),
            None => {}
        }
        if let Some(height) = height {
            let width = window.viewport_size().width;
            window.resize(gpui::size(width, height));
        }
        cx.notify();
    }

    /// More in a glass circle, then the glass capsule.
    fn controls(
        &self,
        opened: f32,
        (circle, capsule): (Glass, Glass),
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let slider = slider_width(window.viewport_size().width);
        div()
            .flex()
            .size_full()
            .items_center()
            .gap(Space::S)
            .when(MAC, |row| row.child(div().flex_1()))
            .child(self.more(circle, theme))
            .child(self.capsule(opened, capsule, slider, theme, cx))
    }

    fn more(&self, glass: Glass, theme: &Theme) -> gpui::Div {
        let more = self.choose.clone();
        round(
            glass,
            theme,
            IconButton::new("mini-more", Icon::More, "More").on_click(move |event, window, cx| {
                let menu = Choice::Menu(Kind::Player, event.position(), false);
                more(menu, window, cx)
            }),
        )
    }

    /// Lyrics, Up Next and Volume. Volume turns the capsule into a `slider` where it stands,
    /// `opened` of the way, and back. It never touches the volume itself: the slider does.
    fn capsule(
        &self,
        opened: f32,
        glass: Glass,
        slider: Pixels,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let volume = self.player.read(cx).volume_position();
        let speaker = IconButton::new("mini-volume", volume_icon(volume), "Volume")
            .glyph_size(GLYPH)
            .on_click(cx.listener(|mini, _, _, cx| {
                mini.volume_open = !mini.volume_open;
                cx.notify();
            }));
        let marker = Marker::default();
        let pane = |id: &'static str, icon: Icon, label: &'static str, pane: Panel| {
            let on = self.pane == Some(pane);
            let button = IconButton::new(id, icon, label)
                .glyph_size(GLYPH)
                .map(|button| if self.large { button } else { button.solid() })
                .selected(on)
                .fades(1. - opened)
                .on_click(cx.listener(move |mini, _, window, cx| mini.toggle(pane, window, cx)));
            // On the cover the one showing has a white circle, which travels, as in the full
            // player.
            let mut colors = if on && self.large {
                theme.with_appearance(false)
            } else {
                theme.clone()
            };
            if self.large {
                colors.colors.selection = colors.colors.selection.opacity(0.);
            }
            div()
                .relative()
                .when(on, |button| button.child(marker.here()))
                .child(themed(colors, button))
        };
        // The speaker stands at the capsule's outer end, so that it stays where it is as the
        // capsule grows. `along` counts the buttons from there.
        let at = |place: gpui::Div, along: Pixels| {
            let place = place.absolute().top(CAPSULE_PADDING);
            if MAC {
                place.right(along)
            } else {
                place.left(along)
            }
        };
        let place = |button: f32| at(div(), CAPSULE_PADDING + (BUTTON + CAPSULE_PADDING) * button);
        let (lyrics, queue) = if MAC { (2., 1.) } else { (1., 2.) };
        let closed = BUTTON * 3. + CAPSULE_PADDING * 4.;
        let open = BUTTON + CAPSULE_PADDING + slider + Space::M + Space::S;
        // Tab goes from the speaker to its slider, and otherwise along the capsule.
        let mut speaker = Some(
            place(0.)
                .debug_selector(|| "mini-volume-trigger".to_owned())
                .child(speaker),
        );
        let capsule = frame::on_band(glass_surface(glass, theme))
            .relative()
            .flex_none()
            .h(BUTTON + CAPSULE_PADDING * 2.)
            .w(closed + (open - closed) * opened)
            .children(if MAC { None } else { speaker.take() })
            .when(!self.volume_open, |capsule| {
                let circle = MarkerStyle {
                    color: gpui::white().opacity(0.9 * (1. - opened)),
                    radius: BUTTON / 2.,
                    shadow: Vec::new(),
                };
                capsule
                    .when(self.large, |capsule| {
                        capsule.child(marker.track("mini-switcher", circle))
                    })
                    .child(place(lyrics).child(pane(
                        "mini-lyrics",
                        Icon::Lyrics,
                        "Lyrics",
                        Panel::Lyrics,
                    )))
                    .child(place(queue).child(pane(
                        "mini-queue",
                        Icon::Queue,
                        "Up Next",
                        Panel::UpNext,
                    )))
            })
            .children(speaker);
        let set = self.player.clone();
        capsule.when(self.volume_open, |capsule| {
            capsule.child(
                at(div(), BUTTON + CAPSULE_PADDING + Space::S)
                    .id("mini-volume-content")
                    .w(slider)
                    .opacity(opened)
                    .on_key_down(cx.listener(|mini, event: &gpui::KeyDownEvent, window, cx| {
                        if is_volume_escape(&event.keystroke) {
                            // The speaker is the tab stop immediately before the slider. Move
                            // focus there before removing the slider from the window.
                            window.focus_prev(cx);
                            mini.volume_open = false;
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        Slider::new("mini-volume-slider", "Volume", volume as f32)
                            .value_text(format!("{:.0}%", volume * 100.))
                            .on_change(move |value, _, cx| {
                                set.update(cx, |player, cx| {
                                    player.set_volume_position(value.into(), cx)
                                });
                            }),
                    ),
            )
        })
    }

    /// Moves the colours on, and says whether they are moving. A window that is not drawn asks for
    /// no more.
    fn wander(&mut self, still: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        if still || !self.player.read(cx).is_playing() {
            (self.drifted, self.drifts) = (None, None);
            return;
        }
        let since = self.drifted.replace(now);
        let passed = since.map_or(0., |since| now.duration_since(since).as_secs_f64());
        self.drift += passed.min(0.1);
        self.drifts = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIELD_FRAME).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        }));
    }

    /// The song's name with Like and More, its progress, and the buttons, for the cover's foot.
    fn foot(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, subtitle) = now_playing(&self.state, &self.player, cx);
        let state = self.state.read(cx);
        let song = self.player.read(cx).song.clone();
        let like = song.filter(|_| state.signed_in()).map(|song| {
            let liked = state.rating_of(&song.video_id) == Rating::Like;
            let state = self.state.clone();
            let (icon, label) = if liked {
                (Icon::HeartFilled, "Remove from Liked Music")
            } else {
                (Icon::Heart, "Like")
            };
            let like = IconButton::new("mini-like", icon, label)
                .selected(liked)
                .on_click(move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        let _ = state.toggle_rating(&song, Rating::Like);
                        cx.notify();
                    });
                });
            round(Glass::ClearCircle, theme, like)
        });
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(17.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .truncate()
                    .child(title),
            )
            .when(!subtitle.is_empty(), |words| {
                words.child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(17.))
                        .text_color(theme.colors.text_secondary)
                        .truncate()
                        .child(subtitle),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(Space::S)
                    .child(words)
                    .children(like)
                    .child(self.more(Glass::ClearCircle, theme)),
            )
            .child(frame::on_band(timeline(&self.player, cx).large()))
            .child(frame::on_band(self.buttons(cx)))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        transport(
            &self.state,
            &self.player,
            Transport {
                mode: px(17.),
                skip: px(25.),
                play: px(32.),
                button: px(34.),
                play_button: px(40.),
                quiet_modes: true,
            },
            cx,
        )
        .justify_between()
    }

    /// Lyrics or Up Next, which has Autoplay over it.
    fn pane(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match self.pane? {
            Panel::Lyrics => arrive("mini-lyrics-pane", px(-14.), self.lyrics.clone())
                .fills()
                .into_any_element(),
            Panel::UpNext => {
                let state = self.state.clone();
                let on = self.state.read(cx).queue_controls().autoplay;
                let autoplay = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(48.))
                    .mx(Space::L)
                    .border_b_1()
                    .border_color(theme.colors.hairline)
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Autoplay")
                    .child(
                        Switch::new("mini-autoplay", "Autoplay", on)
                            .bare()
                            .on_change(move |on, _, cx| {
                                state.update(cx, |state, cx| {
                                    state.set_autoplay(on);
                                    cx.notify();
                                })
                            }),
                    );
                let queue = div().size_full().flex().flex_col().child(autoplay).child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .pt(Space::M)
                        .child(self.queue.clone()),
                );
                arrive("mini-queue-pane", px(-14.), queue)
                    .fills()
                    .into_any_element()
            }
        })
    }

    /// The cover from edge to edge, with everything standing on it or on its colours.
    fn large(
        &mut self,
        (revealed, opened): (f32, f32),
        theme: &Theme,
        corner: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let view = window.viewport_size();
        let high = cover_height(view, self.pane.is_some());
        let wide = |of: Pixels| f64::from(f32::from(of));
        let moves = self.cover.has_motion() && (revealed > 0. || self.pane.is_some());
        let still = theme.reduce_motion || theme.performance;
        self.wander(still || !moves, cx);
        if moves {
            let scene = Scene {
                width: wide(view.width),
                height: wide(view.height),
                cover: immersive::Cover {
                    x: 0.,
                    y: 0.,
                    width: wide(view.width),
                    height: wide(high),
                },
                continues: wide(view.height - high).max(60.),
                words_x: None,
                controls_y: wide(high),
                strength: 1.,
                seconds: self.drift,
            };
            let part = |of: f32| high / view.height * of;
            let moving = self.drifted.is_some();
            // Under the pane they are all there is, and they come up over the cover's foot.
            let seam = self.pane.map(|_| Veil {
                from: part(0.74),
                to: part(1.),
                most: 1.,
            });
            let hover = (revealed > 0.).then(|| Veil {
                from: part(0.36),
                to: part(0.95),
                most: HOVERED,
            });
            for (at, veil) in [(0, hover), (1, seam)] {
                if veil.is_some() {
                    self.cover.make_veiled(at, scene, veil, moving, window, cx);
                }
            }
        }
        let area = || div().absolute().top_0().left_0().w_full();
        let shade = |most: f32| gpui::black().opacity(most);
        let extra = if theme.reduce_transparency || theme.increase_contrast {
            0.25
        } else {
            0.
        };
        let round = |on: bool| if on { corner } else { px(0.) };
        let alone = self.pane.is_none();
        let mut drawn = Vec::new();
        if !self.cover.has_motion() {
            drawn.push(
                area()
                    .h(high)
                    .flex()
                    .items_center()
                    .justify_center()
                    .pb(high * 0.3)
                    .child(
                        icon(Icon::Albums)
                            .size(px(56.))
                            .text_color(gpui::white().opacity(0.16)),
                    )
                    .into_any_element(),
            );
        }
        let corners = Corners {
            top_left: corner,
            top_right: corner,
            bottom_left: round(alone),
            bottom_right: round(alone),
        };
        drawn.push(
            area()
                .h(high)
                .child(self.cover.melting((view.width, high), corners, revealed))
                .into_any_element(),
        );
        if self.pane.is_some() {
            drawn.extend(self.cover.veiled(1, corner));
            // It comes in with the colours, so that no edge shows where the cover ends.
            let end = high / view.height;
            let ground = if theme.reduce_transparency {
                Hsla::from(gpui::rgb(0x121212))
            } else {
                shade(0.16 + extra)
            };
            drawn.push(
                area()
                    .h_full()
                    .rounded(corner)
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(ground.opacity(0.), end * 0.74),
                        linear_color_stop(ground, end),
                    ))
                    .into_any_element(),
            );
        }
        if revealed > 0. {
            drawn.extend(self.cover.veiled(0, corner).map(|colours| {
                area()
                    .h_full()
                    .opacity(revealed)
                    .child(colours)
                    .into_any_element()
            }));
            // The head carries the window's buttons, and the foot the words.
            drawn.push(
                area()
                    .h(px(76.))
                    .rounded_t(corner)
                    .opacity(revealed)
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(shade(0.2 + extra), 0.),
                        linear_color_stop(shade(0.), 1.),
                    ))
                    .into_any_element(),
            );
            drawn.push(
                area()
                    .h_full()
                    .rounded_b(corner)
                    .opacity(revealed)
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(shade(0.), high / view.height * 0.45),
                        linear_color_stop(shade(0.2 + extra), high / view.height),
                    ))
                    .into_any_element(),
            );
        }
        // Any of the cover moves the window. A finger cannot point at it first, and taps.
        drawn.push(
            frame::drags("mini-cover", window, cx)
                .h(high)
                .on_click(cx.listener(|mini, _, _, cx| mini.point(true, cx)))
                .into_any_element(),
        );
        drawn.extend(self.pane(theme, cx).map(|pane| {
            div()
                .absolute()
                .top(high)
                .left_0()
                .right_0()
                .bottom_0()
                .overflow_hidden()
                .child(pane)
                .into_any_element()
        }));
        if revealed > 0. {
            let slider = large_slider_width(view.width);
            let capsule = self.capsule(opened, Glass::ClearCapsule, slider, theme, cx);
            let corner = div().absolute().top(px(12.)).opacity(revealed);
            // The capsule is the first glass there is: a small one before it would not be glass.
            drawn.push(
                if MAC {
                    corner.right(px(12.))
                } else {
                    corner.left(px(12.))
                }
                .child(capsule)
                .into_any_element(),
            );
            drawn.push(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(high)
                    .flex()
                    .flex_col()
                    .justify_end()
                    .p(INSET)
                    .pb(px(10.))
                    .opacity(revealed)
                    .child(self.foot(theme, cx))
                    .into_any_element(),
            );
        }
        drawn
    }

    /// Follows the pointer over the top `high` of the window. GPUI's own hover goes by where the
    /// pointer last was, and takes it to be there still when it has left the window over that part.
    fn watch(&self, high: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let (moved, left) = (cx.entity().downgrade(), cx.entity().downgrade());
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        let over = bounds.contains(&event.position);
                        let _ = moved.update(cx, |mini, cx| mini.point(over, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = left.update(cx, |mini, cx| mini.point(false, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(high)
    }

    /// Swaps the song for the controls at once, and back once the pointer has been away for a
    /// moment, so that brushing past an edge does not take them from under the hand.
    fn point(&mut self, over: bool, cx: &mut Context<Self>) {
        if over {
            self.leaving = None;
            if !std::mem::replace(&mut self.hovered, true) {
                cx.notify();
            }
        } else if self.hovered && self.leaving.is_none() {
            self.leaving = Some(cx.spawn(async move |mini, cx| {
                cx.background_executor().timer(LINGER).await;
                let _ = mini.update(cx, |mini, cx| {
                    mini.leaving = None;
                    mini.hovered = false;
                    cx.notify();
                });
            }));
        }
    }
}

/// How much of what is behind the window its own colour covers. The desktop is blurred where the
/// system can do it, and then the text can be read with less of it covered.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Backing {
    Solid,
    /// The desktop shows through, blurred.
    Blurred,
    /// The desktop shows through as it is.
    Clear,
}

impl Backing {
    fn of(window: &Window, theme: &Theme) -> Self {
        // Nothing mixes the windows of an X11 desktop with no compositor. GPUI leaves the frame to
        // the desktop there, and that is how to tell.
        let mixed = !cfg!(target_os = "linux")
            || matches!(window.window_decorations(), Decorations::Client { .. });
        if theme.reduce_transparency || theme.performance || !mixed {
            Backing::Solid
        } else if blurs() {
            Backing::Blurred
        } else {
            Backing::Clear
        }
    }

    /// What lies between the desktop and the card. The old Mac card let about half of the desktop
    /// through (`assets/release-showcase/mac-mini-player.jpg`). A tint darker, or lighter, than the
    /// app's own page does that and still leaves the text its contrast over a white or black one.
    fn tint(self, theme: &Theme) -> Hsla {
        let covers = match self {
            Backing::Solid => return theme.colors.background,
            _ if theme.increase_contrast => 0.92,
            Backing::Blurred => 0.58,
            Backing::Clear => 0.8,
        };
        let tint = if theme.dark { 0x0C0C0C } else { 0xFFFFFF };
        Hsla::from(gpui::rgb(tint)).opacity(covers)
    }

    fn appearance(self) -> WindowBackgroundAppearance {
        match self {
            Backing::Solid => WindowBackgroundAppearance::Opaque,
            // Asked for everywhere: a compositor that cannot do it leaves the window clear.
            _ => WindowBackgroundAppearance::Blurred,
        }
    }

    /// The window's colours over this backing. Grey text goes grey on grey over a desktop, so
    /// what stands back is the text's own colour, thinned, as the Mac's vibrancy has it.
    fn theme(self, theme: &Theme) -> Theme {
        let mut theme = theme.clone();
        if self != Backing::Solid {
            let colors = &mut theme.colors;
            colors.text_secondary = colors.text_primary.opacity(0.78);
            colors.hairline = colors.glass_border;
        }
        theme
    }
}

/// Whether the system blurs what is behind a window. macOS and Windows do. Of the Linux desktops
/// only KDE Plasma is known to, on Wayland, where GPUI can ask for it.
fn blurs() -> bool {
    // Development only: `GOOSIC_BLUR=1` or `0`, to look at either.
    if let Some(held) = std::env::var_os("GOOSIC_BLUR") {
        return held == "1";
    }
    if !cfg!(target_os = "linux") {
        return true;
    }
    let set = |name| std::env::var(name).unwrap_or_default();
    kde_on_wayland(&set("XDG_CURRENT_DESKTOP"), &set("WAYLAND_DISPLAY"))
}

fn kde_on_wayland(desktop: &str, wayland: &str) -> bool {
    !wayland.is_empty() && desktop.split(':').any(|name| name == "KDE")
}

/// A round button of glass. Clear glass, which bends the cover behind it, is drawn round the button;
/// the card's is the button's own.
fn round(glass: Glass, theme: &Theme, button: IconButton) -> gpui::Div {
    let button = button.size(CIRCLE).glyph_size(GLYPH);
    if glass == Glass::ClearCircle {
        div()
            .relative()
            .flex_none()
            .occlude()
            .rounded_full()
            .child(glass_surface(glass, theme))
            .child(button)
    } else {
        frame::on_band(button.style(ButtonStyle::Glass))
    }
}

/// Whether glass is the system's own, which can lie over the desktop as well as over a page.
fn system_glass() -> bool {
    gpui::NATIVE_GLASS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the desktop shows through the mini player's card, or can.
pub fn shows_through(window: &Window, theme: &Theme) -> bool {
    Backing::of(window, theme) != Backing::Solid
}

/// The same slider on the cover, where the capsule has only the window's buttons beside it.
fn large_slider_width(cover: Pixels) -> Pixels {
    let window_buttons = if MAC {
        LIGHTS + Space::L
    } else {
        Size::CAPTION_WIDTH * 2.
    };
    let capsule = BUTTON + CAPSULE_PADDING + Space::M + Space::S;
    (cover - window_buttons - capsule - px(12.) - Space::S).clamp(px(60.), px(150.))
}

/// The slider in the capsule: 118 points, or what a narrow card has left beside its buttons and the
/// window's.
fn slider_width(card: Pixels) -> Pixels {
    (card - beside_slider()).clamp(px(60.), px(118.))
}

fn beside_slider() -> Pixels {
    let capsule = BUTTON + CAPSULE_PADDING + Space::M + Space::S;
    let window_buttons = if MAC {
        LIGHTS + Space::L
    } else {
        Size::CAPTION_WIDTH * 2.
    };
    Space::L + CIRCLE + Space::S * 2. + capsule + window_buttons
}

fn is_volume_escape(key: &gpui::Keystroke) -> bool {
    key.key == "escape" && !key.modifiers.modified()
}

/// The song's name, or the controls, over the same place.
fn layer(shown: f32) -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .opacity(shown)
}

impl Render for MiniPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let plain = cx.global::<Theme>().clone();
        let backing = Backing::of(window, &plain);
        let large = self.large && window.viewport_size().height >= LEAST_LARGE;
        let theme = if large {
            over_colours(&plain)
        } else {
            backing.theme(&plain)
        };
        let appearance = match backing {
            // The cover leaves nothing of the desktop to see but round its corners, which only
            // Linux leaves to the window.
            Backing::Blurred | Backing::Clear if large => {
                if cfg!(target_os = "linux") {
                    WindowBackgroundAppearance::Transparent
                } else {
                    WindowBackgroundAppearance::Opaque
                }
            }
            backing => backing.appearance(),
        };
        if self.appearance.replace(appearance) != Some(appearance) {
            window.set_background_appearance(appearance);
        }
        let clear = backing != Backing::Solid && !large;
        set_see_through(window, clear && !system_glass(), cx);
        let glass = if clear && system_glass() {
            (Glass::ClearCircle, Glass::ClearCapsule)
        } else {
            (Glass::Control, Glass::Capsule)
        };
        let corner = match window.window_decorations() {
            Decorations::Client { tiling } if !tiling.is_tiled() => CORNER,
            _ => px(0.),
        };
        // Where the compositor blurs behind the window, it follows the card's shape.
        window.set_client_corner_radii(Corners::all(corner));
        if large {
            let (song, request) = {
                let player = self.player.read(cx);
                (player.song.clone(), player.artwork_request())
            };
            let scope = crate::artwork::visual_scope(self.state.read(cx));
            let request = crate::artwork_attempt::Request::Track(request);
            let allowed = self.cover.context(scope, request, window, cx);
            let url = song.and_then(|song| song.thumbnail).filter(|_| allowed);
            self.cover.show(
                url.as_deref(),
                Cut::Melt,
                |mini| &mut mini.cover,
                window,
                cx,
            );
        } else {
            self.cover.rest(window, cx);
            (self.drifted, self.drifts) = (None, None);
        }
        let (title, subtitle) = now_playing(&self.state, &self.player, cx);
        let art = self
            .player
            .read(cx)
            .song
            .as_ref()
            .map_or(Artwork::Empty, |track| {
                track_cover(track, COVER, window.scale_factor())
            });
        let (name, small) = (
            theme.text(TextRole::PlayerTitle),
            theme.text(TextRole::PlayerSubtitle),
        );
        // The keyboard finds the controls without a pointer.
        let bare = large && (self.player.read(cx).song.is_none() || self.cover.failed());
        let menu = self.menus.read(cx).is_open();
        let shows = self.hovered
            || self.volume_open
            || menu
            || bare
            || (!self.focus.is_focused(window) && window.last_input_was_keyboard());
        let revealed = follow(
            "mini-reveals",
            if shows { 1. } else { 0. },
            Motion::PanelSwap,
            window,
            cx,
        );
        #[cfg(target_os = "macos")]
        crate::mac::fade_window_buttons(window, revealed);
        let volume_opened = follow(
            "mini-volume-opens",
            if self.volume_open { 1. } else { 0. },
            Motion::PanelSwap,
            window,
            cx,
        );
        let changed = appear(
            SharedString::from(format!("song-{title}")),
            Motion::PanelSwap,
            window,
            cx,
        );
        let words = div()
            .id("mini-song")
            .role(gpui::Role::Group)
            .aria_label(title.clone())
            .aria_description(subtitle.clone())
            // A finger cannot point at it first.
            .on_click(cx.listener(|mini, _, _, cx| mini.point(true, cx)))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(18.))
                    .font_weight(name.weight)
                    .truncate()
                    .child(title),
            )
            .when(!subtitle.is_empty(), |words| {
                words.child(
                    div()
                        .text_size(small.size)
                        .line_height(px(16.))
                        .text_color(small.color)
                        .truncate()
                        .child(subtitle),
                )
            });
        let header = div()
            .relative()
            .flex_none()
            .h(COVER)
            .when(revealed < 1., |place| {
                let cover = div()
                    .flex_none()
                    .rounded(Radius::ARTWORK)
                    .shadow(vec![gpui::BoxShadow {
                        color: gpui::black().opacity(0.18),
                        offset: gpui::point(px(0.), px(1.)),
                        blur_radius: px(3.),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .child(artwork(art, COVER, false, &theme));
                place.child(
                    layer(1. - revealed)
                        .gap(Space::M)
                        .child(cover)
                        .child(words.opacity(changed)),
                )
            })
            .when(revealed > 0., |place| {
                place.child(layer(revealed).child(self.controls(
                    volume_opened,
                    glass,
                    &theme,
                    window,
                    cx,
                )))
            });
        let pane = (!large)
            .then(|| self.pane(&theme, cx))
            .flatten()
            .map(|pane| {
                div()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(theme.colors.hairline)
                    .child(pane)
            });
        let high = if large {
            cover_height(window.viewport_size(), self.pane.is_some())
        } else {
            Size::MINI_PLAYER_HEIGHT
        };
        let body = if large {
            self.large((revealed, volume_opened), &theme, corner, window, cx)
        } else {
            vec![
                frame::drag_band("mini-band", window, cx).into_any_element(),
                div()
                    .flex_none()
                    .h(Size::MINI_PLAYER_HEIGHT)
                    .px(Space::L)
                    .pt(px(10.))
                    .pb(Space::M)
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(header)
                    .child(timeline(&self.player, cx).large())
                    .child(self.buttons(cx))
                    .into_any_element(),
            ]
        };
        let menu = self.choose.clone();
        let opens_menu = move |event: &MouseDownEvent, window: &mut Window, cx: &mut gpui::App| {
            cx.stop_propagation();
            menu(
                Choice::Menu(Kind::Player, event.position, false),
                window,
                cx,
            );
        };
        let keys = self.choose.clone();
        let card = focus_navigation(
            div()
                .image_cache(Covers::shared(cx))
                .id("mini-player")
                .track_focus(&self.focus),
        )
        .on_key_down(
            cx.listener(move |mini, event: &gpui::KeyDownEvent, window, cx| {
                if mini.volume_open && is_volume_escape(&event.keystroke) {
                    // If focus is elsewhere (including the volume trigger), keep it there.
                    // The slider handles its own Escape before this listener.
                    mini.volume_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                let control = !mini.focus.is_focused(window) && !song_has_focus(window);
                let mac = cfg!(target_os = "macos");
                if let Some(pressed) = shortcut(&event.keystroke, mac, false, control) {
                    let keys = keys.clone();
                    window.defer(cx, move |window, cx| {
                        keys(Choice::Shortcut(pressed), window, cx)
                    });
                    cx.stop_propagation();
                } else if mini.pane == Some(Panel::UpNext)
                    && mini
                        .queue
                        .clone()
                        .update(cx, |queue, cx| queue.typed(&event.keystroke, window, cx))
                {
                    cx.stop_propagation();
                }
            }),
        )
        .relative()
        .size_full()
        .overflow_hidden()
        .rounded(corner)
        .capture_key_down(cx.listener(|mini, event: &gpui::KeyDownEvent, _, cx| {
            if mini.menus.read(cx).is_open()
                && mini
                    .menus
                    .clone()
                    .update(cx, |menus, cx| menus.hear(&event.keystroke, cx))
            {
                cx.stop_propagation();
            }
        }))
        // The menu has a window of its own, which does not see a press in this one.
        .capture_any_mouse_down(cx.listener(|mini, _, _, cx| {
            mini.menus.update(cx, |menus, cx| menus.leave(cx));
        }))
        .on_mouse_down(MouseButton::Right, opens_menu.clone())
        .map(|card| {
            if large {
                card.bg(linear_gradient(
                    180.,
                    linear_color_stop(gpui::rgb(0x2C2C30), 0.),
                    linear_color_stop(gpui::rgb(0x121214), 1.),
                ))
            } else {
                card.bg(backing.tint(&theme))
            }
        })
        .text_color(theme.colors.text_primary)
        .font_family(goosic_gpui_kit::UI_FONT)
        .flex()
        .flex_col()
        .children(body)
        .children(pane)
        .when(revealed > 0., |card| {
            let caption = frame::small_caption(window, &theme, corner);
            card.children(caption.map(|caption| caption.opacity(revealed)))
        })
        .child(self.watch(high, cx))
        // Over everything and stopping nothing: the band that moves the window, and the
        // buttons, would each hide the pointer from what lies under them.
        .child(
            div()
                .id("mini-pointer")
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(high)
                .on_mouse_down(MouseButton::Right, opens_menu),
        )
        .child(self.menus.clone())
        .children(frame::edges(window, &theme, corner));
        themed(theme, card)
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use goosic_shell_support::catalog::Track;
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::shortcuts::Shortcut;

    type Pressed = Rc<RefCell<Vec<Shortcut>>>;

    fn song(name: &str) -> Track {
        Track {
            id: name.into(),
            title: name.into(),
            subtitle: String::new(),
            artist: String::new(),
            artist_id: None,
            album: String::new(),
            album_id: None,
            duration: String::new(),
            video_id: name.into(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        }
    }

    /// The mini player on Up Next with two songs waiting, and the shortcuts it asks for.
    fn open(cx: &mut TestAppContext) -> (Entity<MiniPlayer>, Pressed, &mut VisualTestContext) {
        open_with_queue(cx, true)
    }

    fn open_with_queue(
        cx: &mut TestAppContext,
        queued: bool,
    ) -> (Entity<MiniPlayer>, Pressed, &mut VisualTestContext) {
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            crate::artwork::install(cx);
            goosic_gpui_kit::init(cx);
            Preferences::hold(cx);
            Preferences::change(cx, |kept| kept.mini_large_artwork = false);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        if queued {
            state.update(cx, |state, _| {
                state.enqueue(song("one"), false);
                state.enqueue(song("two"), false);
            });
        }
        let player = cx.new(|cx| Player::new(None, state.clone(), cx));
        let pressed = Pressed::default();
        let choose: OnChoose = {
            let pressed = pressed.clone();
            Rc::new(move |choice, _, _| {
                if let Choice::Shortcut(one) = choice {
                    pressed.borrow_mut().push(one);
                }
            })
        };
        let (mini, cx) =
            cx.add_window_view(|window, cx| MiniPlayer::new(state, player, choose, window, cx));
        mini.update_in(cx, |mini, window, cx| {
            mini.toggle(Panel::UpNext, window, cx)
        });
        cx.run_until_parked();
        (mini, pressed, cx)
    }

    /// How much `text` stands out over a desktop of `behind`, through the window.
    fn contrast(theme: &Theme, backing: Backing, text: Hsla, behind: Hsla) -> f32 {
        let over = |top: Hsla, under: gpui::Rgba| {
            let top = gpui::Rgba::from(top);
            let mix = |a: f32, b: f32| a * top.a + b * (1. - top.a);
            gpui::Rgba {
                r: mix(top.r, under.r),
                g: mix(top.g, under.g),
                b: mix(top.b, under.b),
                a: 1.,
            }
        };
        let light = |color: gpui::Rgba| {
            let linear = |v: f32| match v {
                v if v <= 0.04045 => v / 12.92,
                v => ((v + 0.055) / 1.055).powf(2.4),
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        };
        let page = over(backing.tint(theme), behind.into());
        let (text, page) = (light(over(text, page)), light(page));
        (text.max(page) + 0.05) / (text.min(page) + 0.05)
    }

    #[test]
    fn text_can_be_read_over_any_desktop() {
        for dark in [false, true] {
            for backing in [Backing::Solid, Backing::Blurred, Backing::Clear] {
                let theme = backing.theme(&Theme::new(dark));
                for behind in [gpui::white(), gpui::black()] {
                    let title = contrast(&theme, backing, theme.colors.text_primary, behind);
                    let artist = contrast(&theme, backing, theme.colors.text_secondary, behind);
                    assert!(title >= 4.5, "{title} {dark} {backing:?}");
                    assert!(artist >= 3., "{artist} {dark} {backing:?}");
                }
            }
        }
    }

    #[test]
    fn only_plasma_on_wayland_is_taken_to_blur() {
        assert!(kde_on_wayland("KDE", "wayland-0"));
        assert!(!kde_on_wayland("KDE", ""));
        assert!(!kde_on_wayland("ubuntu:GNOME", "wayland-0"));
    }

    #[test]
    fn the_open_volume_leaves_the_narrowest_card_its_other_controls() {
        for width in [px(280.), Size::MINI_PLAYER_WIDTH] {
            assert!(slider_width(width) + beside_slider() <= width);
        }
        assert!(slider_width(Size::MINI_PLAYER_WIDTH) >= px(100.));
    }

    #[gpui::test]
    fn reduced_transparency_makes_the_window_solid(cx: &mut TestAppContext) {
        let (mini, _, cx) = open(cx);
        for reduce in [true, false] {
            cx.update(|_, cx| cx.global_mut::<Theme>().reduce_transparency = reduce);
            mini.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            let asked = mini.read_with(cx, |mini, _| mini.appearance);
            let solid = asked == Some(WindowBackgroundAppearance::Opaque);
            // A test window on Linux has no compositor either.
            assert_eq!(solid, reduce || cfg!(target_os = "linux"));
        }
    }

    #[gpui::test]
    fn the_controls_linger_when_the_pointer_leaves(cx: &mut TestAppContext) {
        let (mini, _, cx) = open(cx);
        let hovered = |cx: &mut VisualTestContext| mini.read_with(cx, |mini, _| mini.hovered);
        mini.update(cx, |mini, cx| mini.point(true, cx));
        mini.update(cx, |mini, cx| mini.point(false, cx));
        cx.executor().advance_clock(LINGER / 2);
        assert!(hovered(cx));
        // Coming back in time keeps them.
        mini.update(cx, |mini, cx| mini.point(true, cx));
        cx.executor().advance_clock(LINGER * 2);
        assert!(hovered(cx));
        mini.update(cx, |mini, cx| mini.point(false, cx));
        cx.executor().advance_clock(LINGER * 2);
        assert!(!hovered(cx));
    }

    #[test]
    fn pane_swaps_do_not_request_a_resize() {
        assert_eq!(
            toggle_pane(Some(Panel::UpNext), Panel::Lyrics, false),
            (Some(Panel::Lyrics), None)
        );
        assert_eq!(
            toggle_pane(Some(Panel::Lyrics), Panel::UpNext, true),
            (Some(Panel::UpNext), None)
        );
    }

    #[test]
    fn only_open_and_close_request_the_default_height() {
        for pane in [Panel::Lyrics, Panel::UpNext] {
            for (large, open, closed) in [
                (false, EXPANDED, Size::MINI_PLAYER_HEIGHT),
                (true, LARGE + LARGE_PANE, LARGE),
            ] {
                assert_eq!(toggle_pane(None, pane, large), (Some(pane), Some(open)));
                assert_eq!(toggle_pane(Some(pane), pane, large), (None, Some(closed)));
            }
        }
    }

    #[gpui::test]
    fn empty_up_next_stays_centered_and_readable_when_the_mini_is_resized(cx: &mut TestAppContext) {
        let (mini, _, cx) = open_with_queue(cx, false);
        cx.simulate_accessibility_activation();
        // The real expanded mini, with a synthetic empty queue. The minimum supported
        // expanded layout is 360pt high, even at the mini's 280pt minimum width.
        for (width, height) in [(280., 360.), (320., 360.), (420., 680.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            cx.run_until_parked();
            assert!(mini.read_with(cx, |mini, cx| mini
                .state
                .read(cx)
                .queue()
                .entries
                .is_empty()));
            let viewport = cx.debug_bounds("queue-empty-viewport").unwrap();
            let content = cx.debug_bounds("queue-empty-content").unwrap();
            assert!(viewport.top() >= Size::MINI_PLAYER_HEIGHT);
            assert!(viewport.bottom() <= px(height));
            assert!(content.top() >= viewport.top() && content.bottom() <= viewport.bottom());
            assert!(content.left() >= viewport.left() && content.right() <= viewport.right());
            let icon = cx.debug_bounds("queue-empty-icon").unwrap();
            let title = cx.debug_bounds("queue-empty-title").unwrap();
            let detail = cx.debug_bounds("queue-empty-detail").unwrap();
            assert_eq!(icon.size, gpui::size(px(36.), px(36.)));
            assert!(title.size.height > px(0.) && detail.size.height > px(0.));
            assert!(icon.bottom() <= title.top() && title.bottom() <= detail.top());
            for bounds in [icon, title, detail] {
                assert!(bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom());
                assert!(bounds.left() >= viewport.left() && bounds.right() <= viewport.right());
            }
            assert!((content.center().y - viewport.center().y).abs() <= px(1.));
            let tree: serde_json::Value = serde_json::from_str(
                &cx.update(|window, _| window.debug_a11y_tree_json().unwrap()),
            )
            .unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let mut statuses = nodes.iter().filter(|(_, node)| {
                node["aria"]["role"] == "Status"
                    && node["aria"]["label"]
                        == "Queue is empty. Choose a song or video to start a queue."
            });
            let (id, empty) = statuses
                .next()
                .unwrap_or_else(|| panic!("the real visible empty queue status: {tree}"));
            assert!(
                statuses.next().is_none(),
                "empty queue must expose exactly one status"
            );
            assert_eq!(empty["aria"]["role"], "Status");
            assert_eq!(
                empty["aria"]["label"],
                "Queue is empty. Choose a song or video to start a queue."
            );
            assert!(empty["aria"]["on_action"].as_array().is_none_or(|actions| {
                !actions
                    .iter()
                    .any(|action| action == "Focus" || action == "Click")
            }));
            assert_ne!(tree["gpui_focus"].as_str(), Some(id.as_str()));
        }
    }

    #[gpui::test]
    fn failed_lyrics_message_and_retry_fit_the_short_expanded_mini(cx: &mut TestAppContext) {
        use goosic_gpui::state::Words;
        let (mini, _, cx) = open_with_queue(cx, false);
        let state = mini.read_with(cx, |mini, _| mini.state.clone());
        state.update(cx, |state, cx| {
            // No host or connection exists in this fixture. A lookup on this synthetic
            // track truthfully fails; no music or lyrics are fetched or played.
            state.play_from_shelf(song("fixture-lyrics"));
            state.take_orders();
            cx.notify();
        });
        mini.update_in(cx, |mini, window, cx| {
            mini.toggle(Panel::Lyrics, window, cx)
        });
        cx.simulate_accessibility_activation();
        let initial_queue = state.read_with(cx, |state, _| state.queue());
        let notified = Rc::new(std::cell::Cell::new(0u32));
        let count = notified.clone();
        let _subscription =
            cx.update(|_, cx| cx.observe(&state, move |_, _| count.set(count.get() + 1)));
        for (width, height) in [(280., 360.), (320., 360.), (420., 680.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            cx.run_until_parked();
            assert_eq!(
                state.read_with(cx, |state, _| state.lyrics.words.clone()),
                Words::Failed
            );
            let viewport = cx.debug_bounds("lyrics-message-viewport").unwrap();
            let icon = cx.debug_bounds("lyrics-message-icon").unwrap();
            let title = cx.debug_bounds("lyrics-message-title").unwrap();
            let detail = cx.debug_bounds("lyrics-message-detail").unwrap();
            let retry = cx.debug_bounds("lyrics-message-retry").unwrap();
            assert!(viewport.top() >= Size::MINI_PLAYER_HEIGHT && viewport.bottom() <= px(height));
            for bounds in [icon, title, detail, retry] {
                assert!(
                    bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom(),
                    "a visible lyric message element is clipped: {bounds:?} in {viewport:?}"
                );
                assert!(bounds.left() >= viewport.left() && bounds.right() <= viewport.right());
            }
            assert_eq!(icon.size.height, px(36.));
            assert!(retry.size.height >= Size::MIN_HIT_TARGET);
            assert!(
                icon.bottom() <= title.top()
                    && title.bottom() <= detail.top()
                    && detail.bottom() <= retry.top()
            );
            let center = (icon.top() + retry.bottom()) / 2.;
            assert!(
                (center - viewport.center().y).abs() <= px(1.),
                "message and Retry sit {center:?}, not in pane center {:?}",
                viewport.center().y
            );
            let tree: serde_json::Value = serde_json::from_str(
                &cx.update(|window, _| window.debug_a11y_tree_json().unwrap()),
            )
            .unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let status = nodes
                .values()
                .find(|node| {
                    node["aria"]["role"] == "Status"
                        && node["aria"]["label"] == "Lyrics didn't load"
                })
                .unwrap_or_else(|| panic!("visible lyrics status: {tree}"));
            assert_eq!(status["aria"]["role"], "Status");
            assert_eq!(status["aria"]["label"], "Lyrics didn't load");
            assert_eq!(
                status["aria"]["description"],
                "Check your connection, then try again."
            );
            let action = nodes
                .values()
                .find(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == "Try Again"
                })
                .unwrap_or_else(|| panic!("visible retry button: {tree}"));
            assert_eq!(action["aria"]["role"], "Button");
            assert_eq!(action["aria"]["label"], "Try Again");
            assert!(action["aria"]["on_action"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|action| action == "Click")
                    && actions.iter().any(|action| action == "Focus")));
            // Retry remains callable and never changes the queue. With no service, its
            // honest result is still the failure state; no real audio or catalog lookup.
            let before = notified.get();
            cx.simulate_click(retry.center(), gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(
                notified.get() > before,
                "the visible Retry button received the click"
            );
            assert_eq!(state.read_with(cx, |state, _| state.queue()), initial_queue);
            assert_eq!(
                state.read_with(cx, |state, _| state.lyrics.words.clone()),
                Words::Failed
            );
        }
        // The same status surface keeps its alignment when the lookup has no action.
        cx.simulate_resize(gpui::size(px(280.), px(360.)));
        for words in [Words::Loading, Words::Missing] {
            state.update(cx, |state, cx| {
                state.lyrics.words = words;
                cx.notify();
            });
            cx.run_until_parked();
            let viewport = cx.debug_bounds("lyrics-message-viewport").unwrap();
            let icon = cx.debug_bounds("lyrics-message-icon").unwrap();
            let detail = cx.debug_bounds("lyrics-message-detail").unwrap();
            assert!(icon.top() >= viewport.top() && detail.bottom() <= viewport.bottom());
            assert!(((icon.top() + detail.bottom()) / 2. - viewport.center().y).abs() <= px(1.));
            assert!(cx.debug_bounds("lyrics-message-retry").is_none());
        }
    }

    #[gpui::test]
    fn switching_mini_panes_preserves_manually_resized_bounds(cx: &mut TestAppContext) {
        let (mini, _, cx) = open(cx);
        // A synthetic desktop, and both a short and tall card. A native resize on a
        // pane change would reset either to 560 points even without animation.
        for (width, height) in [(320., 360.), (420., 680.)] {
            let requested = gpui::size(px(width), px(height));
            cx.simulate_resize(requested);
            let before = cx.update(|window, _| window.bounds());
            assert_eq!(before.size, requested);
            for pane in [Panel::Lyrics, Panel::UpNext] {
                mini.update_in(cx, |mini, window, cx| mini.toggle(pane, window, cx));
                cx.run_until_parked();
                assert_eq!(mini.read_with(cx, |mini, _| mini.pane), Some(pane));
                assert_eq!(cx.update(|window, _| window.bounds()), before);
            }
        }
    }

    #[gpui::test]
    fn escape_closes_volume_and_restores_keyboard_focus_to_its_trigger(cx: &mut TestAppContext) {
        let (mini, pressed, cx) = open(cx);
        // Hover reveals the controls; clicking the real trigger gives it the keyboard.
        cx.simulate_mouse_move(gpui::point(px(80.), px(24.)), None, gpui::Modifiers::none());
        cx.run_until_parked();
        let trigger = cx.debug_bounds("mini-volume-trigger").unwrap().center();
        cx.simulate_click(trigger, gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(mini.read_with(cx, |mini, _| mini.volume_open));
        let speaker = cx.update(|window, cx| window.focused(cx)).unwrap();

        cx.simulate_keystrokes("tab");
        assert_ne!(
            cx.update(|window, cx| window.focused(cx)),
            Some(speaker.clone())
        );
        cx.simulate_keystrokes("shift-escape");
        assert!(mini.read_with(cx, |mini, _| mini.volume_open));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!mini.read_with(cx, |mini, _| mini.volume_open));
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            Some(speaker.clone())
        );
        assert_eq!(mini.read_with(cx, |mini, _| mini.pane), Some(Panel::UpNext));

        // Return reopens the slider using the restored trigger; Escape on the trigger also closes
        // it, but must not move focus or send a shortcut to the main window.
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        cx.run_until_parked();
        assert!(mini.read_with(cx, |mini, _| mini.volume_open));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!mini.read_with(cx, |mini, _| mini.volume_open));
        assert_eq!(cx.update(|window, cx| window.focused(cx)), Some(speaker));
        assert!(pressed.borrow().is_empty());

        // The pointer can still toggle the same speaker in both layouts.
        for was_open in [false, true] {
            let trigger = cx.debug_bounds("mini-volume-trigger").unwrap().center();
            cx.simulate_mouse_move(trigger, None, gpui::Modifiers::none());
            cx.simulate_click(trigger, gpui::Modifiers::none());
            cx.run_until_parked();
            assert_eq!(mini.read_with(cx, |mini, _| mini.volume_open), !was_open);
        }
    }

    #[gpui::test]
    fn a_song_removed_from_up_next_leaves_the_window_its_keys(cx: &mut TestAppContext) {
        let (mini, pressed, cx) = open(cx);
        // The last thing Tab stops at is the last song.
        cx.update(|window, cx| window.focus_prev(cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("delete");
        cx.run_until_parked();
        mini.read_with(cx, |mini, cx| {
            assert_eq!(mini.state.read(cx).queue().entries.len(), 1);
        });
        cx.simulate_keystrokes("space secondary-right");
        assert_eq!(*pressed.borrow(), [Shortcut::Toggle, Shortcut::Next]);
    }

    #[gpui::test]
    fn the_volume_keys_on_a_song_change_the_volume(cx: &mut TestAppContext) {
        let (_mini, pressed, cx) = open(cx);
        cx.update(|window, cx| window.focus_prev(cx));
        cx.run_until_parked();
        let song = cx.update(|window, cx| window.focused(cx));
        cx.simulate_keystrokes("secondary-up secondary-down");
        assert_eq!(*pressed.borrow(), [Shortcut::Louder, Shortcut::Quieter]);
        assert_eq!(cx.update(|window, cx| window.focused(cx)), song);
        cx.simulate_keystrokes("up");
        assert_ne!(cx.update(|window, cx| window.focused(cx)), song);
    }

    #[gpui::test]
    fn space_on_a_song_pauses_and_enter_plays_it(cx: &mut TestAppContext) {
        let (mini, pressed, cx) = open(cx);
        cx.update(|window, cx| window.focus_prev(cx));
        cx.run_until_parked();
        let current = |mini: &MiniPlayer, cx: &gpui::App| mini.state.read(cx).queue().current;
        let before = mini.read_with(cx, current);
        let press = |cx: &mut VisualTestContext, key: &'static str| {
            cx.simulate_keystrokes(key);
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
        };
        press(cx, "space");
        assert_eq!(*pressed.borrow(), [Shortcut::Toggle]);
        assert_eq!(mini.read_with(cx, current), before);
        press(cx, "enter");
        assert_eq!(mini.read_with(cx, current), Some(1));

        // A button is still pressed by it.
        cx.update(|window, cx| {
            window.focus(&mini.read(cx).focus.clone(), cx);
            window.focus_next(cx);
        });
        cx.run_until_parked();
        press(cx, "space");
        assert_eq!(pressed.borrow().len(), 1);
    }

    #[gpui::test]
    fn the_speaker_shows_and_hides_the_slider_and_never_touches_the_volume(
        cx: &mut TestAppContext,
    ) {
        let (mini, _, cx) = open(cx);
        let level = |cx: &mut VisualTestContext| {
            mini.read_with(cx, |mini, cx| mini.player.read(cx).volume_position())
        };
        for large in [false, true] {
            cx.update(|_, cx| Preferences::change(cx, |kept| kept.mini_large_artwork = large));
            cx.run_until_parked();
            let before = level(cx);
            cx.simulate_mouse_move(gpui::point(px(80.), px(24.)), None, gpui::Modifiers::none());
            cx.run_until_parked();
            for open in [true, false, true, false] {
                let trigger = cx.debug_bounds("mini-volume-trigger").unwrap().center();
                cx.simulate_mouse_move(trigger, None, gpui::Modifiers::none());
                cx.simulate_click(trigger, gpui::Modifiers::none());
                cx.run_until_parked();
                assert_eq!(mini.read_with(cx, |mini, _| mini.volume_open), open);
                assert_eq!(level(cx), before);
            }
        }
    }

    #[gpui::test]
    fn the_artwork_switch_resizes_the_window_and_keeps_its_width(cx: &mut TestAppContext) {
        let (mini, _, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(400.), EXPANDED));
        for (large, height) in [(true, LARGE + LARGE_PANE), (false, EXPANDED)] {
            cx.update(|_, cx| Preferences::change(cx, |kept| kept.mini_large_artwork = large));
            cx.run_until_parked();
            assert_eq!(
                cx.update(|window, _| window.bounds().size),
                gpui::size(px(400.), height)
            );
            assert_eq!(mini.read_with(cx, |mini, _| mini.pane), Some(Panel::UpNext));
        }
    }

    #[test]
    fn a_short_window_shares_its_height_between_cover_and_pane() {
        let of = |height: f32, pane| cover_height(gpui::size(px(320.), px(height)), pane);
        assert_eq!(of(320., false), px(320.));
        assert_eq!(of(720., true), px(320.));
        assert_eq!(of(450., true), px(250.));
        assert_eq!(of(260., true), LEAST_COVER);
    }

    #[gpui::test]
    fn a_right_click_opens_the_menu_in_a_window_of_its_own(cx: &mut TestAppContext) {
        let (mini, _, cx) = open(cx);
        let count = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.windows().len());
        let press = |cx: &mut VisualTestContext, button| {
            let at = gpui::point(px(200.), px(90.));
            cx.simulate_mouse_down(at, button, gpui::Modifiers::none());
            cx.simulate_mouse_up(at, button, gpui::Modifiers::none());
            cx.run_until_parked();
        };
        assert_eq!(count(cx), 1);
        press(cx, MouseButton::Right);
        assert_eq!(count(cx), 2);
        assert!(mini.read_with(cx, |mini, cx| mini.menus.read(cx).is_open()));
        press(cx, MouseButton::Left);
        assert_eq!(count(cx), 1);
        assert!(!mini.read_with(cx, |mini, cx| mini.menus.read(cx).is_open()));
    }

    #[gpui::test]
    fn the_controls_leave_with_the_pointer(cx: &mut TestAppContext) {
        let (mini, _, cx) = open(cx);
        let at = gpui::point(px(80.), px(24.));
        for _ in 0..2 {
            cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
            assert!(mini.read_with(cx, |mini, _| mini.hovered));
            // Nothing says where the pointer went.
            cx.simulate_event(MouseExitEvent {
                position: at,
                ..Default::default()
            });
            cx.run_until_parked();
            cx.executor().advance_clock(LINGER * 2);
            cx.run_until_parked();
            assert!(!mini.read_with(cx, |mini, _| mini.hovered));
        }
    }
}

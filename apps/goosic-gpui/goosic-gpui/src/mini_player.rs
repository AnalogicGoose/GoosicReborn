//! The mini player: a small window of its own that keeps above the others (NativeMacMiniPlayer).
//! The desktop shows through it. Pointing at it swaps the cover and the song's name for its
//! controls; Lyrics and Up Next open under it.
//!
//! It plays nothing itself. The main window's player does, and this asks for what it can do.

use std::time::Duration;

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::motion::{appear, arrive, follow};
use goosic_gpui_kit::{
    artwork, focus_navigation, glass_surface, icon, set_see_through, song_has_focus, themed,
    tooltip, Artwork, ButtonStyle, Glass, Icon, IconButton, Motion, Radius, Size, Slider, Space,
    TextRole, Theme,
};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, Corners, Decorations, Entity, FocusHandle, Hsla,
    Pixels, Role, SharedString, Subscription, Task, Window, WindowBackgroundAppearance,
};

use crate::covers::Covers;
use crate::frame;
use crate::lyrics_view::LyricsView;
use crate::menus::{Kind, Menus};
use crate::page::{track_cover, Choice, OnChoose};
use crate::player::Player;
use crate::player_bar::{now_playing, timeline, transport, volume_icon, Transport};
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
/// A window button, as large as the Mac's.
const LIGHT: Pixels = px(14.);
/// How long the controls stay once the pointer has left.
const LINGER: Duration = Duration::from_millis(350);
/// The card's corners, where the system does not round its windows.
const CORNER: Pixels = px(14.);

/// The pane changes independently of the window. Only opening or closing the card
/// asks the OS to resize it; swapping its content leaves a manually resized card alone.
fn toggle_pane(current: Option<Panel>, pane: Panel) -> (Option<Panel>, Option<Pixels>) {
    let next = (current != Some(pane)).then_some(pane);
    let height = match (current, next) {
        (None, Some(_)) => Some(EXPANDED),
        (Some(_), None) => Some(Size::MINI_PLAYER_HEIGHT),
        _ => None,
    };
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
    choose: OnChoose,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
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
            choose,
            focus,
            _subscriptions: subscriptions,
        }
    }

    fn toggle(&mut self, pane: Panel, window: &mut Window, cx: &mut Context<Self>) {
        let (next, height) = toggle_pane(self.pane, pane);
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

    /// More in a glass circle, then the glass capsule: Lyrics, Up Next and Volume. Volume turns the
    /// capsule into a slider where it stands, `opened` of the way.
    fn controls(
        &self,
        opened: f32,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let volume = self.player.read(cx).volume_position();
        let more = self.choose.clone();
        let more = frame::on_band(
            IconButton::new("mini-more", Icon::More, "More")
                .size(CIRCLE)
                .glyph_size(GLYPH)
                .style(ButtonStyle::Glass)
                .on_click(move |event, window, cx| {
                    let menu = Choice::Menu(Kind::Player, event.position(), false);
                    more(menu, window, cx)
                }),
        );
        let speaker = IconButton::new("mini-volume", volume_icon(volume), "Volume")
            .glyph_size(GLYPH)
            .on_click(cx.listener(|mini, _, _, cx| {
                mini.volume_open = !mini.volume_open;
                cx.notify();
            }));
        let pane = |id: &'static str, icon: Icon, label: &'static str, pane: Panel| {
            IconButton::new(id, icon, label)
                .glyph_size(GLYPH)
                .solid()
                .selected(self.pane == Some(pane))
                .fades(1. - opened)
                .on_click(cx.listener(move |mini, _, window, cx| mini.toggle(pane, window, cx)))
        };
        let place = |from_right: f32| {
            div()
                .absolute()
                .top(CAPSULE_PADDING)
                .right(CAPSULE_PADDING + (BUTTON + CAPSULE_PADDING) * from_right)
        };
        let slider = slider_width(window.viewport_size().width);
        let closed = BUTTON * 3. + CAPSULE_PADDING * 4.;
        let open = BUTTON + CAPSULE_PADDING + slider + Space::M + Space::S;
        let capsule = frame::on_band(glass_surface(Glass::Capsule, theme))
            .relative()
            .flex_none()
            .h(BUTTON + CAPSULE_PADDING * 2.)
            .w(closed + (open - closed) * opened)
            .when(!self.volume_open, |capsule| {
                capsule
                    .child(place(2.).child(pane(
                        "mini-lyrics",
                        Icon::Lyrics,
                        "Lyrics",
                        Panel::Lyrics,
                    )))
                    .child(place(1.).child(pane(
                        "mini-queue",
                        Icon::Queue,
                        "Up Next",
                        Panel::UpNext,
                    )))
            })
            // Tab goes from the speaker to its slider, though the slider stands before it.
            .child(
                place(0.)
                    .debug_selector(|| "mini-volume-trigger".to_owned())
                    .child(speaker),
            );
        let set = self.player.clone();
        let capsule = capsule.when(self.volume_open, |capsule| {
            capsule.child(
                div()
                    .id("mini-volume-content")
                    .absolute()
                    .top(CAPSULE_PADDING)
                    .right(BUTTON + CAPSULE_PADDING + Space::S)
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
        });
        div()
            .flex()
            .size_full()
            .items_center()
            .gap(Space::S)
            .children(window_buttons(window, &self.choose))
            .child(div().flex_1())
            .child(more)
            .child(capsule)
    }

    /// Swaps the song for the controls at once, and back once the pointer has been away for a
    /// moment, so that brushing past an edge does not take them from under the hand.
    fn point(&mut self, over: bool, cx: &mut Context<Self>) {
        if over {
            self.leaving = None;
            self.hovered = true;
            cx.notify();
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

/// The slider in the capsule: 118 points, or what a narrow card has left beside its buttons.
fn slider_width(card: Pixels) -> Pixels {
    let buttons = LIGHT * 3. + Space::S * 4. + CIRCLE;
    let capsule = BUTTON + CAPSULE_PADDING + Space::M + Space::S;
    (card - Space::L * 2. - buttons - capsule).clamp(px(60.), px(118.))
}

/// The Mac's Close, Minimise and Zoom, which here goes back to the whole of Goosic. A Mac has its
/// own, and gets only the room for them.
fn window_buttons(window: &Window, choose: &OnChoose) -> Vec<AnyElement> {
    if cfg!(target_os = "macos") {
        return Vec::new();
    }
    type Press = Box<dyn Fn(&mut Window, &mut App)>;
    let show = choose.clone();
    let mut buttons: Vec<(&'static str, &'static str, u32, Icon, Press)> = vec![(
        "mini-close",
        "Close the mini player",
        0xFF5F57,
        Icon::Close,
        Box::new(|window, _| window.remove_window()),
    )];
    if window.window_controls().minimize {
        buttons.push((
            "mini-minimize",
            "Minimize",
            0xFEBC2E,
            Icon::WindowMinimize,
            Box::new(|window, _| window.minimize_window()),
        ));
    }
    buttons.push((
        "mini-show",
        "Show in Goosic",
        0x28C840,
        Icon::FullPlayer,
        Box::new(move |window, cx| show(Choice::ShowMain, window, cx)),
    ));
    buttons
        .into_iter()
        .map(|(id, label, color, glyph, press)| {
            frame::on_band(
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(label)
                    .tooltip(tooltip(label))
                    .tab_index(0)
                    .size(LIGHT)
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(gpui::rgb(color))
                    .border_1()
                    .border_color(gpui::black().opacity(0.14))
                    .focus_visible(|light| light.border_color(gpui::white()))
                    .active(|light| light.opacity(0.7))
                    .child(
                        icon(glyph)
                            .size(px(10.))
                            .text_color(gpui::black().opacity(0.6)),
                    )
                    .on_click(move |_, window, cx| press(window, cx)),
            )
            .into_any_element()
        })
        .collect()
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
        let plain = cx.global::<Theme>();
        let backing = Backing::of(window, plain);
        let theme = backing.theme(plain);
        let appearance = backing.appearance();
        if self.appearance.replace(appearance) != Some(appearance) {
            window.set_background_appearance(appearance);
            set_see_through(window, backing != Backing::Solid, cx);
        }
        let corner = match window.window_decorations() {
            Decorations::Client { tiling } if !tiling.is_tiled() => CORNER,
            _ => px(0.),
        };
        // Where the compositor blurs behind the window, it follows the card's shape.
        window.set_client_corner_radii(Corners::all(corner));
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
        let shows = self.hovered || self.volume_open || !self.focus.is_focused(window);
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
            .child(
                div()
                    .text_size(small.size)
                    .line_height(px(16.))
                    .text_color(small.color)
                    .truncate()
                    .child(subtitle),
            );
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
                place.child(layer(revealed).child(self.controls(volume_opened, &theme, window, cx)))
            });
        let pane = self.pane.map(|pane| {
            div()
                .flex_1()
                .min_h_0()
                .border_t_1()
                .border_color(theme.colors.hairline)
                .child(match pane {
                    Panel::Lyrics => {
                        let lyrics = self.lyrics.clone();
                        arrive("mini-lyrics-pane", px(-14.), lyrics)
                            .fills()
                            .into_any_element()
                    }
                    Panel::UpNext => {
                        let queue = div().size_full().pt(Space::M).child(self.queue.clone());
                        arrive("mini-queue-pane", px(-14.), queue)
                            .fills()
                            .into_any_element()
                    }
                })
        });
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
                }
            }),
        )
        .relative()
        .size_full()
        .overflow_hidden()
        .rounded(corner)
        .bg(backing.tint(&theme))
        .text_color(theme.colors.text_primary)
        .font_family(".SystemUIFont")
        .flex()
        .flex_col()
        .child(frame::drag_band("mini-band", window, cx))
        .child(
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
                .child(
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
                    .justify_between(),
                ),
        )
        .children(pane)
        // Over everything and stopping nothing: the band that moves the window, and the
        // buttons, would each hide the pointer from what lies under them.
        .child(
            div()
                .id("mini-pointer")
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(Size::MINI_PLAYER_HEIGHT)
                .on_hover(cx.listener(|mini, over: &bool, _, cx| mini.point(*over, cx))),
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
        std::env::set_var("GOOSIC_WEB_HOST_PATH", "/nowhere/goosic-web-host");
        cx.update(|cx| {
            crate::artwork::install(cx);
            goosic_gpui_kit::init(cx);
            crate::preferences::Preferences::hold(cx);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            state.enqueue(song("one"), false);
            state.enqueue(song("two"), false);
        });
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
            let volume = BUTTON + CAPSULE_PADDING + slider_width(width) + Space::M + Space::S;
            let beside = LIGHT * 3. + CIRCLE + Space::S * 4.;
            assert!(volume + beside + Space::L * 2. <= width);
        }
        assert_eq!(slider_width(Size::MINI_PLAYER_WIDTH), px(118.));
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
            toggle_pane(Some(Panel::UpNext), Panel::Lyrics),
            (Some(Panel::Lyrics), None)
        );
        assert_eq!(
            toggle_pane(Some(Panel::Lyrics), Panel::UpNext),
            (Some(Panel::UpNext), None)
        );
    }

    #[test]
    fn only_open_and_close_request_the_default_height() {
        for pane in [Panel::Lyrics, Panel::UpNext] {
            assert_eq!(toggle_pane(None, pane), (Some(pane), Some(EXPANDED)));
            assert_eq!(
                toggle_pane(Some(pane), pane),
                (None, Some(Size::MINI_PLAYER_HEIGHT))
            );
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
}

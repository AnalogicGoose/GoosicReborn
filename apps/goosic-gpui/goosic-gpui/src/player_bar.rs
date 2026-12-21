//! The floating player: Shuffle, Previous, Play/Pause, Next, Repeat; the cover and the song over
//! a thin timeline; then More, Lyrics, Queue and Volume (UI_DESIGN.md, the main player). With
//! little room the buttons take a row under the song; none is dropped.
//!
//! The full and the mini player show the same song and the same buttons, larger and smaller.

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{
    artwork, glass_surface, tooltip, Glass, Icon, IconButton, Radius, Size, Slider, Space,
    TextRole, Theme, Timeline,
};
use goosic_shell_support::navigation::RepeatMode;
use goosic_shell_support::playback::time_text;
use gpui::{div, prelude::*, px, App, Entity, Pixels, Role, SharedString, Window};

use crate::menus::Kind;
use crate::page::{cover, Choice, OnChoose};
use crate::player::Player;
use crate::shell::Panel;

/// The glyphs' sizes, which draw them as large as the Mac's symbols: 15 for a mode, 17 to skip, 19
/// for Play and 16 in the panel buttons.
const MODE_GLYPH: Pixels = px(17.);
const SKIP_GLYPH: Pixels = px(21.);
const PLAY_GLYPH: Pixels = px(27.);
const PANEL_GLYPH: Pixels = px(19.);

fn panel_button(id: &'static str, icon: Icon, label: &'static str) -> IconButton {
    IconButton::new(id, icon, label)
        .size(Size::TRANSPORT)
        .glyph_size(PANEL_GLYPH)
}

/// How large the five buttons are drawn.
pub struct Transport {
    pub mode: Pixels,
    pub skip: Pixels,
    pub play: Pixels,
    pub button: Pixels,
    pub play_button: Pixels,
}

/// What is playing, and the line under it.
pub fn now_playing(
    state: &Entity<ShellState>,
    player: &Entity<Player>,
    cx: &App,
) -> (SharedString, SharedString) {
    let advertisement = state.read(cx).advertisement;
    let player = player.read(cx);
    let title = match &player.song {
        Some(song) => song.title.clone().into(),
        None => "Nothing playing".into(),
    };
    let subtitle = if let Some(problem) = &player.problem {
        problem.clone()
    } else if advertisement {
        "Advertisement".into()
    } else {
        match &player.song {
            Some(song) => song.secondary_text().into(),
            None => "Choose a song to start listening".into(),
        }
    };
    (title, subtitle)
}

pub fn volume_icon(volume: f64) -> Icon {
    match volume {
        v if v <= 0. => Icon::VolumeOff,
        v if v < 0.5 => Icon::VolumeLow,
        _ => Icon::VolumeHigh,
    }
}

pub fn timeline(player: &Entity<Player>, cx: &App) -> Timeline {
    let playing = player.read(cx);
    let line = Timeline::new(
        "timeline",
        playing.position(),
        playing.duration(),
        time_text,
    );
    if !playing.can_seek() {
        return line;
    }
    let seek = player.clone();
    line.on_seek(move |to, _, cx| {
        seek.update(cx, |player, cx| player.seek(to, cx));
    })
}

pub fn transport(
    state: &Entity<ShellState>,
    player: &Entity<Player>,
    sizes: Transport,
    cx: &App,
) -> gpui::Div {
    let queue = state.read(cx).queue();
    let advertisement = state.read(cx).advertisement;
    let playing = player.read(cx);
    let position = playing.position();
    let loading = playing.is_loading();
    let can_toggle = playing.can_toggle();
    let (icon, action) = if loading {
        (Icon::Pause, "Loading, pause")
    } else if playing.is_playing() {
        (Icon::Pause, "Pause")
    } else {
        (Icon::Play, "Play")
    };
    // The queue answers each with orders the shell carries out.
    let ask = |ask: fn(&mut ShellState, f64)| {
        let state = state.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| {
                ask(state, position);
                cx.notify();
            });
        }
    };
    let (repeat_icon, repeat) = match queue.repeat {
        RepeatMode::Off => (Icon::Repeat, "Repeat"),
        RepeatMode::All => (Icon::Repeat, "Repeat all"),
        RepeatMode::One => (Icon::RepeatOne, "Repeat one"),
    };
    let nothing = queue.current.is_none();
    let toggle = player.clone();
    div()
        .flex()
        .flex_none()
        .items_center()
        .child(
            IconButton::new("shuffle", Icon::Shuffle, "Shuffle")
                .size(sizes.button)
                .glyph_size(sizes.mode)
                .selected(queue.shuffle)
                .on_click(ask(|state, _| state.toggle_shuffle())),
        )
        .child(
            IconButton::new("previous", Icon::Previous, "Previous")
                .size(sizes.button)
                .glyph_size(sizes.skip)
                .disabled(nothing || advertisement)
                .on_click(ask(|state, at| state.move_track(false, false, at))),
        )
        .child(
            div().when(loading, |button| button.opacity(0.5)).child(
                IconButton::new("play", icon, action)
                    .size(sizes.play_button)
                    .glyph_size(sizes.play)
                    .disabled(!can_toggle)
                    .on_click(move |_, _, cx| {
                        toggle.update(cx, |player, cx| player.toggle(cx));
                    }),
            ),
        )
        .child(
            IconButton::new("next", Icon::Next, "Next")
                .size(sizes.button)
                .glyph_size(sizes.skip)
                .disabled(nothing || advertisement)
                .on_click(ask(|state, at| state.move_track(true, false, at))),
        )
        .child(
            IconButton::new("repeat", repeat_icon, repeat)
                .size(sizes.button)
                .glyph_size(sizes.mode)
                .selected(queue.repeat != RepeatMode::Off)
                .on_click(ask(|state, _| state.cycle_repeat())),
        )
}

#[derive(IntoElement)]
pub struct PlayerBar {
    pub player: Entity<Player>,
    pub state: Entity<ShellState>,
    /// How much room there is between the panels.
    pub available: Pixels,
    /// Whether the volume capsule covers the panel buttons.
    pub volume_open: Entity<bool>,
    /// What the panel beside the page shows.
    pub panel: Option<Panel>,
    pub choose: OnChoose,
}

impl RenderOnce for PlayerBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let stacked = self.available < Size::PLAYER_SINGLE_ROW_MINIMUM;
        let volume_open = *self.volume_open.read(cx);
        let (title, subtitle) = now_playing(&self.state, &self.player, cx);
        let player = self.player.read(cx);
        let has_song = player.song.is_some();
        let volume = player.volume_position() as f32;
        let art = cover(
            player
                .song
                .as_ref()
                .and_then(|song| song.thumbnail.as_deref()),
            Size::PLAYER_COVER,
            window.scale_factor(),
        );

        let timeline = timeline(&self.player, cx);
        let transport = transport(
            &self.state,
            &self.player,
            Transport {
                mode: MODE_GLYPH,
                skip: SKIP_GLYPH,
                play: PLAY_GLYPH,
                button: Size::CONTROL_HEIGHT,
                play_button: Size::TRANSPORT,
            },
            cx,
        );

        let name = theme.text(TextRole::PlayerTitle);
        let detail = theme.text(TextRole::PlayerSubtitle);
        // The cover and the song, with the timeline under both, as Music draws it.
        let song = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .when(!stacked, |song| song.max_w(Size::PLAYER_SONG_MAX_WIDTH))
            .gap(px(3.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .id("open-full-player")
                            .flex_none()
                            .when(has_song, |cover| {
                                let choose = self.choose.clone();
                                cover
                                    .role(Role::Button)
                                    .aria_label("Open the full-screen player")
                                    .tooltip(tooltip("Full-Screen Player"))
                                    .cursor_pointer()
                                    .tab_index(0)
                                    .on_click(move |_, window, cx| {
                                        choose(Choice::FullPlayer, window, cx)
                                    })
                            })
                            .child(artwork(art, Size::PLAYER_COVER, false, &theme)),
                    )
                    .child(
                        div()
                            .id("now-playing")
                            .role(Role::Group)
                            .aria_label(title.clone())
                            .aria_description(subtitle.clone())
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(name.size)
                                    .line_height(px(18.))
                                    .font_weight(name.weight)
                                    .text_color(name.color)
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(detail.size)
                                    .line_height(px(16.))
                                    .text_color(detail.color)
                                    .truncate()
                                    .child(subtitle),
                            ),
                    ),
            )
            .child(timeline);

        let volume_icon = volume_icon(volume.into());
        let speaker = |label: &'static str| {
            let open = self.volume_open.clone();
            panel_button("volume", volume_icon, label).on_click(move |_, _, cx| {
                open.update(cx, |open, cx| {
                    *open = !*open;
                    cx.notify();
                })
            })
        };
        let more = || {
            let choose = self.choose.clone();
            panel_button("more", Icon::More, "More").on_click(move |event, window, cx| {
                let menu = Choice::Menu(Kind::Player, event.position(), true);
                choose(menu, window, cx)
            })
        };
        let side = |panel: Panel| {
            let shown = self.panel == Some(panel);
            let (id, icon, label) = match (panel, shown) {
                (Panel::Lyrics, false) => ("lyrics", Icon::Lyrics, "Show lyrics"),
                (Panel::Lyrics, true) => ("lyrics", Icon::Lyrics, "Hide lyrics"),
                (Panel::UpNext, false) => ("queue", Icon::Queue, "Show Up Next"),
                (Panel::UpNext, true) => ("queue", Icon::Queue, "Hide Up Next"),
            };
            let choose = self.choose.clone();
            panel_button(id, icon, label)
                .selected(shown)
                .on_click(move |_, window, cx| {
                    let choice = match panel {
                        Panel::Lyrics => Choice::Lyrics,
                        Panel::UpNext => Choice::UpNext,
                    };
                    choose(choice, window, cx)
                })
        };
        let gap = Space::XXS;
        // The group keeps its width while the capsule covers it, so nothing in the bar moves, and
        // the buttons underneath are not there to be clicked, focused or announced.
        let panels = div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(gap)
            .h(Size::TRANSPORT)
            .w(Size::TRANSPORT * 4. + gap * 3.);
        let panels = if volume_open {
            let close = self.volume_open.clone();
            let set = self.player.clone();
            panels.child(
                div()
                    .absolute()
                    .right_0()
                    .top(px(-3.))
                    .occlude()
                    .flex()
                    .items_center()
                    .gap(Space::S)
                    .child(more())
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .gap(Space::S)
                            .py(px(3.))
                            .pl(Space::M)
                            .pr(Space::XS)
                            .on_key_down(move |event, _, cx| {
                                if event.keystroke.key == "escape" {
                                    close.update(cx, |open, cx| {
                                        *open = false;
                                        cx.notify();
                                    });
                                    cx.stop_propagation();
                                }
                            })
                            .child(glass_surface(Glass::Capsule, &theme))
                            .child(
                                div().relative().w(Size::PLAYER_VOLUME_SLIDER).child(
                                    Slider::new("volume-slider", "Volume", volume)
                                        .value_text(format!("{:.0}%", volume * 100.))
                                        .on_change(move |value, _, cx| {
                                            set.update(cx, |player, cx| {
                                                player.set_volume_position(value.into(), cx)
                                            });
                                        }),
                                ),
                            )
                            .child(speaker("Hide volume controls")),
                    ),
            )
        } else {
            panels
                .child(more())
                .child(side(Panel::Lyrics))
                .child(side(Panel::UpNext))
                .child(speaker("Show volume controls"))
        };

        let pill = div()
            .id("player")
            .role(Role::Group)
            .aria_label("Player")
            .relative()
            .w_full()
            .max_w(Size::PLAYER_MAX_WIDTH)
            .occlude()
            .rounded(if stacked {
                Radius::POPOVER
            } else {
                Radius::PLAYER
            })
            .child(glass_surface(
                if stacked {
                    Glass::PlayerStacked
                } else {
                    Glass::PlayerPill
                },
                &theme,
            ));
        if stacked {
            pill.h(Size::PLAYER_STACKED_HEIGHT).child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(Space::XS)
                    .px(Space::L)
                    .child(div().flex().flex_none().child(song))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_between()
                            .child(transport)
                            .child(panels),
                    ),
            )
        } else {
            pill.h(Size::PLAYER_HEIGHT).child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(18.))
                    .px(Space::L)
                    .child(transport)
                    .child(song)
                    .child(div().ml_auto().flex_none().child(panels)),
            )
        }
    }
}

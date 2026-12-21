//! The floating player: Shuffle, Previous, Play/Pause, Next, Repeat; the cover and the song over
//! a thin timeline; then More, Lyrics, Queue and Volume (UI_DESIGN.md, the main player). With
//! little room the buttons take a row under the song; none is dropped.
//!
//! A button whose part of `ShellState` is not connected is disabled, and announced so.
//! TODO(contract C2): more and lyrics.

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{
    artwork, glass_surface, Glass, Icon, IconButton, Radius, Size, Slider, Space, TextRole, Theme,
    Timeline,
};
use goosic_shell_support::navigation::RepeatMode;
use goosic_shell_support::playback::time_text;
use gpui::{div, prelude::*, px, App, Entity, Pixels, Role, SharedString, Window};

use crate::page::cover;
use crate::player::Player;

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

#[derive(IntoElement)]
pub struct PlayerBar {
    pub player: Entity<Player>,
    pub state: Entity<ShellState>,
    /// How much room there is between the panels.
    pub available: Pixels,
    /// Whether the volume capsule covers the panel buttons.
    pub volume_open: Entity<bool>,
    pub queue_open: Entity<bool>,
}

impl RenderOnce for PlayerBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let stacked = self.available < Size::PLAYER_SINGLE_ROW_MINIMUM;
        let volume_open = *self.volume_open.read(cx);
        let queue = self.state.read(cx).queue();
        let advertisement = self.state.read(cx).advertisement;
        let player = self.player.read(cx);
        let title: SharedString = match &player.song {
            Some(song) => song.title.clone().into(),
            None => "Nothing playing".into(),
        };
        let subtitle: SharedString = if let Some(problem) = &player.problem {
            problem.clone()
        } else if advertisement {
            "Advertisement".into()
        } else {
            match &player.song {
                Some(song) => song.secondary_text().into(),
                None => "Choose a song to start listening".into(),
            }
        };
        let (icon, action) = if player.is_loading() {
            (Icon::Pause, "Loading, pause")
        } else if player.is_playing() {
            (Icon::Pause, "Pause")
        } else {
            (Icon::Play, "Play")
        };
        let loading = player.is_loading();
        let volume = player.volume_position() as f32;
        let art = cover(
            player
                .song
                .as_ref()
                .and_then(|song| song.thumbnail.as_deref()),
            Size::PLAYER_COVER,
            window.scale_factor(),
        );

        let position = player.position();
        let mut timeline = Timeline::new("timeline", position, player.duration(), time_text);
        if player.can_seek() {
            let seek = self.player.clone();
            timeline = timeline.on_seek(move |to, _, cx| {
                seek.update(cx, |player, cx| player.seek(to, cx));
            });
        }
        let can_toggle = player.can_toggle();
        // The queue answers each with orders the shell carries out.
        let ask = |ask: fn(&mut ShellState, f64)| {
            let state = self.state.clone();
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

        let toggle = self.player.clone();
        let transport = div()
            .flex()
            .flex_none()
            .items_center()
            .child(
                IconButton::new("shuffle", Icon::Shuffle, "Shuffle")
                    .glyph_size(MODE_GLYPH)
                    .selected(queue.shuffle)
                    .on_click(ask(|state, _| state.toggle_shuffle())),
            )
            .child(
                IconButton::new("previous", Icon::Previous, "Previous")
                    .glyph_size(SKIP_GLYPH)
                    .disabled(nothing || advertisement)
                    .on_click(ask(|state, at| state.move_track(false, false, at))),
            )
            .child(
                div().when(loading, |button| button.opacity(0.5)).child(
                    IconButton::new("play", icon, action)
                        .size(Size::TRANSPORT)
                        .glyph_size(PLAY_GLYPH)
                        .disabled(!can_toggle)
                        .on_click(move |_, _, cx| {
                            toggle.update(cx, |player, cx| player.toggle(cx));
                        }),
                ),
            )
            .child(
                IconButton::new("next", Icon::Next, "Next")
                    .glyph_size(SKIP_GLYPH)
                    .disabled(nothing || advertisement)
                    .on_click(ask(|state, at| state.move_track(true, false, at))),
            )
            .child(
                IconButton::new("repeat", repeat_icon, repeat)
                    .glyph_size(MODE_GLYPH)
                    .selected(queue.repeat != RepeatMode::Off)
                    .on_click(ask(|state, _| state.cycle_repeat())),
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
                    .child(artwork(art, Size::PLAYER_COVER, false, &theme))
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

        let volume_icon = match volume {
            0. => Icon::VolumeOff,
            v if v < 0.5 => Icon::VolumeLow,
            _ => Icon::VolumeHigh,
        };
        let speaker = |label: &'static str| {
            let open = self.volume_open.clone();
            panel_button("volume", volume_icon, label).on_click(move |_, _, cx| {
                open.update(cx, |open, cx| {
                    *open = !*open;
                    cx.notify();
                })
            })
        };
        let more = || panel_button("more", Icon::More, "More").disabled(true);
        let up_next = {
            let (open, shown) = (self.queue_open.clone(), *self.queue_open.read(cx));
            let label = if shown {
                "Hide Up Next"
            } else {
                "Show Up Next"
            };
            panel_button("queue", Icon::Queue, label)
                .selected(shown)
                .on_click(move |_, _, cx| {
                    open.update(cx, |open, cx| {
                        *open = !*open;
                        cx.notify();
                    })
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
                .child(panel_button("lyrics", Icon::Lyrics, "Show lyrics").disabled(true))
                .child(up_next)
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

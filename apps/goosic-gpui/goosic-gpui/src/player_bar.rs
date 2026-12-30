//! The floating player: Shuffle, Previous, Play/Pause, Next, Repeat; the cover and the song over
//! a thin timeline; then More, Lyrics, Queue and Volume (UI_DESIGN.md, the main player). With
//! little room the buttons take a row under the song; none is dropped.
//!
//! The full and the mini player show the same song and the same buttons, larger and smaller.

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::motion::{appear, follow, touched};
use goosic_gpui_kit::{
    artwork, glass_surface, glass_surface_joined, icon, tooltip, Artwork, Glass, GlassJoin, Icon,
    IconButton, Motion, Origin, Radius, Size, Slider, Space, TextRole, Theme, Timeline,
};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::navigation::RepeatMode;
use goosic_shell_support::playback::time_text;
use gpui::{div, prelude::*, px, AnyElement, App, Div, Entity, Pixels, Role, SharedString, Window};

use crate::menus::{with_menu, From, Kind};
use crate::page::{track_cover, Choice, OnChoose};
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
    /// Whether Shuffle and Repeat stand back until they are on.
    pub quiet_modes: bool,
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

/// Keep the subtitle as text for ads/errors and an accessible popup button for song metadata.
fn artist_options(
    line: Div,
    subtitle: SharedString,
    song: Option<&Track>,
    choose: &OnChoose,
) -> AnyElement {
    let line = line.child(subtitle.clone());
    let Some(track) = song else {
        return line.into_any_element();
    };
    if subtitle.is_empty() {
        return line.into_any_element();
    }
    let navigation = Kind::TrackNavigation(Box::new(track.clone()));
    let context = Kind::Song(Box::new(track.clone()), From::Player);
    let popup = choose.clone();
    let origin = Origin::default();
    let pressed = origin.clone();
    with_menu(
        line.id("now-playing-artist")
            .relative()
            .child(origin.mark(Radius::ROW))
            .debug_selector(|| "now-playing-artist".into())
            .role(Role::Button)
            .aria_label(format!("Album and artist options for {subtitle}"))
            .tooltip(tooltip("Go to Album or Artist"))
            .cursor_pointer()
            .tab_index(0)
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                popup(
                    Choice::Menu(navigation.clone(), pressed.spot(event.position()), true),
                    window,
                    cx,
                );
            }),
        context,
        &origin,
        choose,
    )
    .min_w_0()
    .into_any_element()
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
    let (Some(generation), Some(song)) = (playing.presentation_generation(cx), &playing.song)
    else {
        return line;
    };
    if !playing.can_seek() {
        return line;
    }
    // A new recording/request gets its own drag state and native accessibility node.
    // Samples and duration corrections within the same acknowledged lease do not.
    let request = playing.artwork_request();
    let video = song.video_id.clone();
    let seek = player.clone();
    line.seek_identity(gpui::ElementId::NamedInteger(
        format!("timeline-seek:{request}:{video}").into(),
        generation,
    ))
    .on_seek(move |to, _, cx| {
        seek.update(cx, |player, cx| {
            // A release/SetValue queued before a redraw still belongs to its old lease.
            if player.presentation_generation(cx) == Some(generation)
                && player.artwork_request() == request
                && player.song.as_ref().is_some_and(|song| song.video_id == video)
                && player.can_seek()
            {
                player.seek(to, cx);
            }
        });
    })
}

pub fn transport(
    state: &Entity<ShellState>,
    player: &Entity<Player>,
    sizes: Transport,
    cx: &App,
) -> gpui::Div {
    let queue = state.read(cx).queue_controls();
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
                .quiet(sizes.quiet_modes)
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
                .quiet(sizes.quiet_modes)
                .selected(queue.repeat != RepeatMode::Off)
                .on_click(ask(|state, _| state.cycle_repeat())),
        )
}

/// The bar's cover, `lift` of the way to being pointed at.
fn lifted(art: Artwork, lift: f32, theme: &Theme) -> impl IntoElement {
    let size = Size::PLAYER_COVER * (1. + 0.06 * lift);
    let edge = (Size::PLAYER_COVER - size) / 2.;
    div()
        .absolute()
        .top(edge)
        .left(edge)
        .size(size)
        .rounded(Radius::ARTWORK)
        .when(lift > 0., |cover| {
            cover.shadow(vec![gpui::BoxShadow {
                color: gpui::black().opacity((0.28 * lift).clamp(0., 1.)),
                offset: gpui::point(px(0.), px(3.)),
                blur_radius: px(6.),
                spread_radius: px(0.),
                inset: false,
            }])
        })
        .child(artwork(art, size, false, theme))
        .when(lift > 0., |cover| {
            cover.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(Radius::ARTWORK)
                    .opacity(lift.clamp(0., 1.))
                    .bg(gpui::black().opacity(0.38))
                    .child(
                        icon(Icon::FullPlayer)
                            .size(size * 0.5 * (0.8 + 0.2 * lift))
                            .text_color(gpui::white()),
                    ),
            )
        })
}

/// The colour of the bar's glass over the page, soft, behind the song's words. The glass shows whatever
/// is under it nearly as it is, so on a bright cover the words need it, and over the page itself it is
/// not seen.
fn behind_words(theme: &Theme) -> Option<Div> {
    // Glass is as much lighter than a dark page, or darker than a light one.
    let glass = if theme.dark { 0.2 } else { 0.06 };
    let glass = theme.colors.text_primary.opacity(glass);
    let clear = !theme.reduce_transparency && !theme.increase_contrast && !theme.performance;
    clear.then(|| {
        div().absolute().inset(px(4.)).shadow(vec![gpui::BoxShadow {
            color: theme.colors.background.blend(glass).opacity(0.65),
            offset: gpui::point(px(0.), px(0.)),
            blur_radius: px(10.),
            spread_radius: px(6.),
            inset: false,
        }])
    })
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
    /// The drop that comes out of its glass.
    pub join: GlassJoin,
    /// Whether covers or a photo pass under it, and the song's words need the page's colour behind them.
    pub shades: bool,
}

impl RenderOnce for PlayerBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let stacked = Size::player_stacks(self.available);
        let volume_open = *self.volume_open.read(cx);
        let (title, subtitle) = now_playing(&self.state, &self.player, cx);
        let player = self.player.read(cx);
        let has_song = player.song.is_some();
        let subtitle_song = if player.problem.is_none() && !self.state.read(cx).advertisement {
            player.song.as_ref()
        } else {
            None
        };
        let subtitle_line = artist_options(
            div()
                .text_size(theme.text(TextRole::PlayerSubtitle).size)
                .line_height(px(16.))
                .text_color(theme.text(TextRole::PlayerSubtitle).color)
                .truncate(),
            subtitle.clone(),
            subtitle_song,
            &self.choose,
        );
        let volume = player.volume_position() as f32;
        let art = player.song.as_ref().map_or(Artwork::Empty, |track| {
            track_cover(track, Size::PLAYER_COVER, window.scale_factor())
        });

        let (touch, watch) = touched(&"open-full-player".into(), window, cx);
        let over = touch.over && has_song;
        // Under the pointer the cover lifts and says that it opens (NativeMacExpandableArtwork).
        let lift = follow(
            "cover-lifts",
            if over { 1. } else { 0. },
            Motion::Lift,
            window,
            cx,
        );
        let changed = appear(
            SharedString::from(format!("song-{title}")),
            Motion::PanelSwap,
            window,
            cx,
        );
        let volume_shown = follow(
            "volume-opens",
            if volume_open { 1. } else { 0. },
            Motion::Hover,
            window,
            cx,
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
                quiet_modes: false,
            },
            cx,
        );

        let name = theme.text(TextRole::PlayerTitle);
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
                            .relative()
                            .size(Size::PLAYER_COVER)
                            .child(watch)
                            .child(lifted(art, lift * touch.scale(0.9), &theme)),
                    )
                    .child(
                        div()
                            .id("now-playing")
                            .role(Role::Group)
                            .aria_label(title.clone())
                            .aria_description(subtitle.clone())
                            .flex()
                            .flex_col()
                            .justify_center()
                            .flex_1()
                            .min_w_0()
                            .relative()
                            .top(px(5.) * (1. - changed))
                            .opacity(changed)
                            .child(
                                // As wide as the words, so nothing is behind where there are none.
                                div()
                                    .self_start()
                                    .max_w_full()
                                    .min_w_0()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .children(self.shades.then(|| behind_words(&theme)).flatten())
                                    .child(
                                        div()
                                            .relative()
                                            .text_size(name.size)
                                            .line_height(px(18.))
                                            .font_weight(name.weight)
                                            .text_color(name.color)
                                            .truncate()
                                            .child(title),
                                    )
                                    .when(!subtitle.is_empty(), |words| words.child(subtitle_line)),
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
            let origin = Origin::default();
            panel_button("more", Icon::More, "More")
                .origin(&origin)
                .on_click(move |event, window, cx| {
                    let menu = Choice::Menu(Kind::Player, origin.spot(event.position()), true);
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
        let panels = panels.when(volume_shown < 1., |panels| {
            let shown = 1. - volume_shown;
            panels
                .child(more().fades(shown))
                .child(side(Panel::Lyrics).fades(shown))
                .child(side(Panel::UpNext).fades(shown))
                .child(speaker("Show volume controls").fades(shown))
        });
        let panels = if volume_shown > 0. {
            let close = self.volume_open.clone();
            let set = self.player.clone();
            panels.child(
                div()
                    .id("volume-capsule")
                    .opacity(volume_shown)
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
                                // It grows from the speaker that opened it.
                                div()
                                    .relative()
                                    .w(Size::PLAYER_VOLUME_SLIDER * (0.5 + 0.5 * volume_shown))
                                    .child(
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
            .child(glass_surface_joined(
                if stacked {
                    Glass::PlayerStacked
                } else {
                    Glass::PlayerPill
                },
                &self.join,
                &theme,
            ));
        if stacked {
            pill.h(Size::player_height(self.available)).child(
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
            pill.h(Size::player_height(self.available)).child(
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, KeyUpEvent, Keystroke, TestAppContext};
    use std::{cell::RefCell, rc::Rc};

    struct ArtistLine {
        track: Track,
        choose: OnChoose,
    }

    impl Render for ArtistLine {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            artist_options(
                div().w(px(200.)).h(px(24.)).truncate(),
                self.track.artist.clone().into(),
                Some(&self.track),
                &self.choose,
            )
        }
    }

    #[gpui::test]
    fn artist_subtitle_opens_options_with_pointer_keyboard_and_context_click(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            cx.set_global(Theme::new(false));
        });
        let track = Track {
            id: "song".into(),
            video_id: "song".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            artist_id: Some("UC_artist".into()),
            album: "Album".into(),
            album_id: Some("MPRE_album".into()),
            subtitle: String::new(),
            duration: String::new(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        };
        let choices = Rc::new(RefCell::new(Vec::new()));
        let chosen = choices.clone();
        let choose: OnChoose = Rc::new(move |choice, _, _| chosen.borrow_mut().push(choice));
        let (_, cx) = cx.add_window_view(|_, _| ArtistLine { track, choose });
        cx.run_until_parked();
        let at = cx.debug_bounds("now-playing-artist").unwrap().center();
        cx.simulate_click(at, Default::default());
        cx.run_until_parked();
        assert!(matches!(
            choices.borrow().last(),
            Some(Choice::Menu(Kind::TrackNavigation(track), _, true)) if track.video_id == "song"
        ));
        choices.borrow_mut().clear();
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        assert!(cx.update(|window, cx| window.focused(cx)).is_some());
        // Like the kit's keyboard tests, press and release Enter: GPUI maps a focused
        // control to a click on key-up, while simulate_keystrokes only sends key-down.
        cx.simulate_keystrokes("enter");
        assert!(choices.borrow().is_empty(), "key-down must not click");
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        });
        cx.run_until_parked();
        assert!(matches!(
            choices.borrow().last(),
            Some(Choice::Menu(Kind::TrackNavigation(track), _, true)) if track.video_id == "song"
        ));
        choices.borrow_mut().clear();
        cx.simulate_mouse_down(at, gpui::MouseButton::Right, Default::default());
        cx.simulate_mouse_up(at, gpui::MouseButton::Right, Default::default());
        cx.run_until_parked();
        assert!(matches!(
            choices.borrow().last(),
            Some(Choice::Menu(Kind::Song(track, From::Player), _, false)) if track.video_id == "song"
        ));
        // Context handlers can open the same captured song again, without consuming
        // the metadata handed to the first mouse event.
        choices.borrow_mut().clear();
        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        assert!(matches!(
            choices.borrow().last(),
            Some(Choice::Menu(Kind::Song(track, From::Player), _, false)) if track.video_id == "song"
        ));
    }
}

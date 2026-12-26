//! The mini player: a small window of its own that keeps above the others (NativeMacMiniPlayer).
//! Pointing at it swaps the song's name for its controls; Lyrics and Up Next open under it.
//!
//! It plays nothing itself. The main window's player does, and this asks for what it can do.

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::motion::{appear, arrive, follow};
use goosic_gpui_kit::{
    artwork, focus_navigation, song_has_focus, Artwork, Icon, IconButton, Motion, Size, Slider,
    Space, TextRole, Theme,
};
use gpui::{
    div, prelude::*, px, Context, Entity, FocusHandle, Pixels, SharedString, Subscription, Window,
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
        let menus = cx.new(|cx| Menus::new(state.clone(), player.clone(), choose.clone(), cx));
        let choose: OnChoose = {
            let (menus, main) = (menus.clone(), choose);
            std::rc::Rc::new(move |choice, window, cx| match choice {
                Choice::Menu(kind, at, above) => {
                    menus.update(cx, |menus, cx| menus.open(kind, at, above, window, cx))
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

    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let volume = self.player.read(cx).volume_position();
        let speaker = frame::on_band(
            IconButton::new("mini-volume", volume_icon(volume), "Volume").on_click(cx.listener(
                |mini, _, _, cx| {
                    mini.volume_open = !mini.volume_open;
                    cx.notify();
                },
            )),
        )
        .debug_selector(|| "mini-volume-trigger".to_owned());
        let row = div().relative().flex().flex_1().items_center();
        if self.volume_open {
            let set = self.player.clone();
            return row.gap(Space::S).px(Space::S).child(speaker).child(
                div()
                    .id("mini-volume-content")
                    .flex_1()
                    .occlude()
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
            );
        }
        let (more, show) = (self.choose.clone(), self.choose.clone());
        row.justify_between()
            .child(frame::on_band(
                IconButton::new("mini-show", Icon::FullPlayer, "Show in Goosic").on_click(
                    move |_, window, cx| {
                        show(Choice::ShowMain, window, cx);
                        window.remove_window();
                    },
                ),
            ))
            .child(frame::on_band(
                IconButton::new("mini-more", Icon::More, "More").on_click(
                    move |event, window, cx| {
                        let menu = Choice::Menu(Kind::Player, event.position(), false);
                        more(menu, window, cx)
                    },
                ),
            ))
            .child(frame::on_band(
                IconButton::new("mini-lyrics", Icon::Lyrics, "Lyrics")
                    .selected(self.pane == Some(Panel::Lyrics))
                    .on_click(
                        cx.listener(|mini, _, window, cx| mini.toggle(Panel::Lyrics, window, cx)),
                    ),
            ))
            .child(frame::on_band(
                IconButton::new("mini-queue", Icon::Queue, "Up Next")
                    .selected(self.pane == Some(Panel::UpNext))
                    .on_click(
                        cx.listener(|mini, _, window, cx| mini.toggle(Panel::UpNext, window, cx)),
                    ),
            ))
            .child(speaker)
            .child(frame::on_band(
                IconButton::new("mini-close", Icon::Close, "Close the mini player")
                    .glyph_size(px(13.))
                    .on_click(|_, window, _| window.remove_window()),
            ))
    }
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
        let theme = cx.global::<Theme>().clone();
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
            Motion::Hover,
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
            .on_click(cx.listener(|mini, _, _, cx| {
                mini.hovered = true;
                cx.notify();
            }))
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(name.size)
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
            .flex()
            .items_center()
            .gap(px(10.))
            .child(artwork(art, COVER, false, &theme))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(revealed < 1., |place| {
                        let shown = (1. - revealed) * changed;
                        place.child(layer(shown).child(words))
                    })
                    .when(revealed > 0., |place| {
                        place.child(layer(revealed).child(self.controls(cx)))
                    }),
            );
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
        focus_navigation(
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
        .bg(theme.colors.background)
        .text_color(theme.colors.text_primary)
        .font_family(".SystemUIFont")
        .flex()
        .flex_col()
        .child(frame::drag_band("mini-band", window, cx))
        .child(
            div()
                .flex_none()
                .h(Size::MINI_PLAYER_HEIGHT)
                .p(Space::L)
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
                .on_hover(cx.listener(|mini, over, _, cx| {
                    mini.hovered = *over;
                    cx.notify();
                })),
        )
        .child(self.menus.clone())
        .children(frame::edges(window, &theme))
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
            crate::preferences::Preferences::hold(cx);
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
}

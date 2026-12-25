//! Up Next: every song in the queue, in the order it plays, beside the page (NativeMacQueuePanel).
//! A press plays from there; dragging, Alt+Up and Alt+Down, or a row's menu move a song.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{icon, Button, Icon, ListRow, Size, Space, TextRole, Theme};
use goosic_shell_support::queue::UNDO_WINDOW_SECONDS;
use gpui::{
    div, prelude::*, px, uniform_list, Context, Entity, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window,
};

use crate::menus::{with_menu, From, Kind};
use crate::page::{cover, OnChoose};

/// A song on its way to another place in the queue, and what follows the pointer meanwhile.
#[derive(Clone)]
struct Dragged {
    entry: u64,
    title: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        div()
            .px(Space::M)
            .py(Space::S)
            .max_w(px(240.))
            .rounded(px(8.))
            .bg(theme.colors.glass_solid)
            .border_1()
            .border_color(theme.colors.glass_border)
            .text_size(px(12.))
            .text_color(theme.colors.text_primary)
            .truncate()
            .child(self.title.clone())
    }
}

pub struct QueuePanel {
    state: Entity<ShellState>,
    choose: OnChoose,
    /// In the full player: larger, with a line between songs and a handle to drag each by.
    immersive: bool,
    scroll: UniformListScrollHandle,
}

/// The clock Clear and Undo are timed by. There is one queue and up to three of these panels (beside
/// the page, in the full player and in the mini player), so they share it: a deadline set by one is
/// read by the others.
fn clock() -> f64 {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64()
}

impl QueuePanel {
    pub fn new(state: Entity<ShellState>, choose: OnChoose) -> Self {
        Self {
            state,
            choose,
            immersive: false,
            scroll: UniformListScrollHandle::new(),
        }
    }

    pub fn immersive(mut self) -> Self {
        self.immersive = true;
        self
    }

    /// Brings the playing song into view, for when the panel opens.
    pub fn show_current(&self, cx: &gpui::App) {
        if let Some(current) = self.state.read(cx).queue().current {
            self.scroll.scroll_to_item(current, ScrollStrategy::Top);
        }
    }

    fn now(&self) -> f64 {
        clock()
    }

    fn ask(&self, cx: &mut Context<Self>, ask: impl FnOnce(&mut ShellState)) {
        self.state.update(cx, |state, cx| {
            ask(state);
            cx.notify();
        });
        cx.notify();
    }

    fn shift(&self, entry: u64, up: bool, cx: &mut Context<Self>) {
        self.ask(cx, |state| {
            let place = state.queue().entries.iter().position(|one| *one == entry);
            if let Some(place) = place {
                state.move_in_queue(
                    entry,
                    if up {
                        place.saturating_sub(1)
                    } else {
                        place + 1
                    },
                );
            }
        });
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        self.ask(cx, |state| state.clear_upcoming(now));
        // Undo leaves on its own once it no longer works.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs_f64(UNDO_WINDOW_SECONDS))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn row(&self, index: usize, scale: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let state = self.state.read(cx);
        let queue = state.queue();
        let Some((entry, track)) = queue
            .entries
            .get(index)
            .and_then(|entry| Some((*entry, state.queue_track(*entry)?)))
        else {
            return div().into_any_element();
        };
        let current = queue.current == Some(index);
        let mut row = ListRow::new(("queue-row", entry), track.title.clone())
            .subtitle(track.artist.clone())
            .artwork(
                cover(track.thumbnail.as_deref(), Size::ROW_ARTWORK, scale),
                false,
            )
            .explicit(track.explicit)
            .selected(current)
            .position(index + 1, queue.entries.len())
            .song()
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.ask(cx, |state| state.jump_to(entry));
            }));
        if !self.immersive {
            row = row.small();
        }
        row = if current {
            row.trailing_icon(Icon::VolumeHigh)
        } else if self.immersive {
            row.trailing_icon(Icon::Reorder)
        } else {
            row.trailing(track.duration.clone())
        };
        let dragged = Dragged {
            entry,
            title: track.title.clone().into(),
        };
        let over = cx.global::<Theme>().colors.fill_strong;
        div()
            .id(("queue-item", entry))
            .relative()
            .w_full()
            .px(px(10.))
            .py(if self.immersive { px(2.) } else { px(6.) })
            .when(self.immersive && index + 1 < queue.entries.len(), |item| {
                item.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px(10.) + Space::S * 2. + Size::ROW_ARTWORK)
                        .right(px(18.))
                        .h(px(1.))
                        .bg(cx.global::<Theme>().colors.hairline),
                )
            })
            .on_drag(dragged, |dragged, _, _, cx| {
                let dragged = dragged.clone();
                cx.new(|_| dragged)
            })
            .drag_over::<Dragged>(move |row, _, _, _| row.bg(over))
            .on_drop(cx.listener(move |panel, dragged: &Dragged, _, cx| {
                panel.ask(cx, |state| state.move_in_queue(dragged.entry, index));
            }))
            .on_key_down(
                cx.listener(move |panel, event: &gpui::KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    match key.key.as_str() {
                        "up" if key.modifiers.alt => panel.shift(entry, true, cx),
                        "down" if key.modifiers.alt => panel.shift(entry, false, cx),
                        "up" if !key.modifiers.modified() => window.focus_prev(cx),
                        "down" if !key.modifiers.modified() => window.focus_next(cx),
                        "delete" | "backspace" if !current => {
                            panel.ask(cx, |state| state.remove_from_queue(entry))
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
            )
            .child(with_menu(
                row,
                Kind::Song(Box::new(track.clone()), From::Queue(entry)),
                &self.choose,
            ))
            .into_any_element()
    }
}

impl Render for QueuePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let queue = self.state.read(cx).queue();
        let small = theme.text(TextRole::Secondary);
        let mut title = theme.text(TextRole::ShelfTitle);
        if self.immersive {
            (title.size, title.line_height) = (px(17.), px(22.));
        }
        let undo = queue
            .undo_deadline
            .is_some_and(|deadline| self.now() < deadline);
        let count = queue.entries.len();
        let scale = window.scale_factor();
        let list = if count == 0 {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(Space::S)
                .px(Space::XL)
                .pb(px(110.))
                .child(
                    icon(Icon::Queue)
                        .size(px(36.))
                        .text_color(theme.colors.text_tertiary),
                )
                .child(
                    div()
                        .text_size(title.size)
                        .font_weight(gpui::FontWeight::BOLD)
                        .child("Queue is empty"),
                )
                .child(
                    div()
                        .text_size(small.size)
                        .text_color(small.color)
                        .text_center()
                        .child("Choose a song or video to start a queue."),
                )
                .into_any_element()
        } else {
            uniform_list(
                "queue-list",
                count,
                cx.processor(move |panel, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|index| panel.row(index, scale, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .pb(Space::L)
            .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme.colors.text_primary)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .px(px(18.))
                    .pb(Space::S)
                    .gap(Space::S)
                    .child(
                        div()
                            .id("queue-title")
                            .role(gpui::Role::Heading)
                            .aria_level(2)
                            .aria_label("Up Next")
                            .text_size(title.size)
                            .line_height(title.line_height)
                            .font_weight(title.weight)
                            .child("Up Next"),
                    )
                    // Where the queue came from, then how much is left.
                    .when(count > 0, |header| {
                        header
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(14.))
                                    .text_color(small.color)
                                    .truncate()
                                    .child(queue.up_next_text.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(Space::S)
                                    .child(
                                        Button::new("clear-queue", "Clear Up Next")
                                            .disabled(!queue.can_clear)
                                            .on_click(
                                                cx.listener(|panel, _, _, cx| panel.clear(cx)),
                                            ),
                                    )
                                    .when(undo, |actions| {
                                        actions.child(Button::new("undo-clear", "Undo").on_click(
                                            cx.listener(|panel, _, _, cx| {
                                                let now = panel.now();
                                                panel.ask(cx, |state| state.undo_clear(now));
                                            }),
                                        ))
                                    }),
                            )
                    }),
            )
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mini player's panel opens long after the one beside the page. Undo is offered in both
    /// for as long as it works, whichever cleared Up Next.
    #[gpui::test]
    fn every_panel_times_undo_by_the_same_clock(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| ShellState::default());
        let choose: OnChoose = std::rc::Rc::new(|_, _, _| {});
        let beside = cx.new(|_| QueuePanel::new(state.clone(), choose.clone()));
        std::thread::sleep(Duration::from_millis(200));
        let mini = cx.new(|_| QueuePanel::new(state.clone(), choose.clone()));
        let (early, late) = cx.update(|cx| (beside.read(cx).now(), mini.read(cx).now()));
        assert!((late - early).abs() < 0.1, "{early} and {late}");
    }
}

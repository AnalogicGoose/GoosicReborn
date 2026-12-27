//! Up Next: every song in the queue, in the order it plays, beside the page (NativeMacQueuePanel).
//! A press plays from there; dragging, Alt+Up and Alt+Down, or a row's menu move a song.

mod find_matches;

use std::time::{Duration, Instant};

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{
    icon, Button, Icon, IconButton, ListRow, Radius, Size, Space, TextField, TextFieldEvent,
    TextRole, Theme,
};
use goosic_shell_support::queue::UNDO_WINDOW_SECONDS;
use goosic_shell_support::queue_engine::{PinnedShuffleDraft, Snapshot};
use gpui::{
    div, prelude::*, px, uniform_list, Context, Entity, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window,
};

use crate::menus::{with_menu, From, Kind};
use crate::page::{track_cover, OnChoose};

/// The panel's side margin. The header, its buttons, every row fill and the lines between rows
/// keep to it, so that a highlight never reaches past what stands above it (UI_DESIGN.md).
const MARGIN: gpui::Pixels = px(18.);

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

/// Undo is queue-wide, even when the user switches windows. The timer that hides
/// it and the code that applies it must use the same monotonic clock.
struct QueueEpoch(Instant);
impl gpui::Global for QueueEpoch {}

fn queue_now(cx: &mut gpui::App) -> f64 {
    let now = cx.background_executor().now();
    if let Some(epoch) = cx.try_global::<QueueEpoch>() {
        (now - epoch.0).as_secs_f64()
    } else {
        cx.set_global(QueueEpoch(now));
        0.
    }
}

/// Open only for the lifetime of this window’s Find interaction. No query or result is persisted.
struct Find {
    field: Entity<TextField>,
    matches: find_matches::Matches,
    profile: Option<String>,
    epoch: Option<u64>,
    opener: Option<gpui::FocusHandle>,
    _events: gpui::Subscription,
}

pub struct QueuePanel {
    state: Entity<ShellState>,
    choose: OnChoose,
    /// In the full player: larger, with a line between songs and a handle to drag each by.
    immersive: bool,
    scroll: UniformListScrollHandle,
    shuffle_draft: Option<PinnedShuffleDraft>,
    shuffle_changed: bool,
    find: Option<Find>,
    /// A one-frame reveal requested by a successful row action; only this panel scrolls.
    reveal: Option<(u64, u64)>,
}

impl QueuePanel {
    pub fn new(state: Entity<ShellState>, choose: OnChoose) -> Self {
        Self {
            state,
            choose,
            immersive: false,
            scroll: UniformListScrollHandle::new(),
            shuffle_draft: None,
            shuffle_changed: false,
            find: None,
            reveal: None,
        }
    }

    pub fn immersive(mut self) -> Self {
        self.immersive = true;
        self
    }

    /// Brings the playing song into view, for when the panel opens.
    pub fn show_current(&self, cx: &gpui::App) {
        if let Some(current) = self.state.read(cx).queue_controls().current {
            self.scroll.scroll_to_item(current, ScrollStrategy::Top);
        }
    }

    fn can_reveal_current(&self, queue: &Snapshot, cx: &gpui::App) -> bool {
        queue.entries.len() > 1
            && queue
                .current
                .is_some_and(|at| queue.entries.get(at).is_some())
            && self.find.is_none()
            && self.shuffle_draft.is_none()
            && !self.state.read(cx).changing_account()
    }

    fn reveal_current(&mut self, cx: &mut Context<Self>) {
        // Re-read at activation rather than bookmarking an old row index.
        let queue = self.state.read(cx).queue();
        if !self.can_reveal_current(&queue, cx) {
            return;
        }
        if let Some(entry) = queue.current.and_then(|at| queue.entries.get(at)) {
            self.reveal_entry(*entry, cx);
        }
    }

    pub(crate) fn reveal_entry(&mut self, entry: u64, cx: &mut Context<Self>) {
        self.reveal = Some((entry, self.state.read(cx).queue().revision));
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opener) = self
            .find
            .take()
            .and_then(|find| find.opener)
            .filter(|focus| focus.is_rendered(window))
        {
            window.focus(&opener, cx);
        }
        cx.notify();
    }

    fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_some() {
            self.close_find(window, cx);
            return;
        }
        if self.shuffle_draft.is_some() || self.state.read(cx).changing_account() {
            return;
        }
        let opener = window.focused(cx);
        let field = cx.new(|cx| TextField::new(cx, "Find in queue", "Song title or artist"));
        let events = cx.subscribe_in(&field, window, |panel, _, event, window, cx| match event {
            TextFieldEvent::Changed(_) => cx.notify(),
            TextFieldEvent::Submitted(_) => panel.step_find(true, cx),
            TextFieldEvent::Cancelled => panel.close_find(window, cx),
        });
        window.focus(&field.read(cx).focus_handle(), cx);
        self.find = Some(Find {
            field,
            matches: Default::default(),
            profile: self
                .state
                .read(cx)
                .account()
                .map(|a| a.webkit_profile_id.clone()),
            epoch: self.state.read(cx).accounts.as_ref().map(|a| a.epoch),
            opener,
            _events: events,
        });
        cx.notify();
    }

    fn refresh_find(&mut self, queue: &Snapshot, cx: &gpui::App) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let state = self.state.read(cx);
        if queue.entries.is_empty()
            || state.changing_account()
            || find.epoch != state.accounts.as_ref().map(|a| a.epoch)
            || find.profile.as_deref() != state.account().map(|a| a.webkit_profile_id.as_str())
        {
            self.find = None;
            return;
        }
        let changed = find.matches.refresh(
            find.field.read(cx).text(),
            queue.revision,
            queue.entries.iter().enumerate().filter_map(|(i, &entry)| {
                let track = state.queue_track(entry)?;
                Some((i, entry, track.title.as_str(), track.artist.as_str()))
            }),
        );
        if changed {
            if let Some((index, _)) = find.matches.current() {
                self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            }
        }
    }

    fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        // Navigation and a queue mutation can arrive before the same redraw.
        self.refresh_find(&self.state.read(cx).queue(), cx);
        if let Some(find) = &mut self.find {
            find.matches.step(forward);
            if let Some((index, _)) = find.matches.current() {
                self.scroll.scroll_to_item(index, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }

    fn find_controls(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let find = self.find.as_ref()?;
        let status = find.matches.status();
        let spoken = find
            .matches
            .current()
            .and_then(|(_, entry)| self.state.read(cx).queue_track(entry))
            .map(|song| format!("{status}, {}, {}", song.title, song.artist))
            .unwrap_or_else(|| status.clone());
        let single = find.matches.count() < 2;
        Some(
            div()
                .flex()
                .flex_col()
                .gap(Space::XS)
                .child(find.field.clone())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .id("queue-find-status")
                                .role(gpui::Role::Status)
                                .aria_label(spoken)
                                .text_size(px(12.))
                                .text_color(theme.colors.text_secondary)
                                .child(status),
                        )
                        .child(
                            div()
                                .flex()
                                .child(
                                    div().debug_selector(|| "queue-find-prev".into()).child(
                                        IconButton::new(
                                            "queue-find-previous",
                                            Icon::Back,
                                            "Previous match",
                                        )
                                        .disabled(single)
                                        .on_click(
                                            cx.listener(|panel, _, _, cx| {
                                                panel.step_find(false, cx)
                                            }),
                                        ),
                                    ),
                                )
                                .child(
                                    div().debug_selector(|| "queue-find-next".into()).child(
                                        IconButton::new(
                                            "queue-find-next",
                                            Icon::Forward,
                                            "Next match",
                                        )
                                        .disabled(single)
                                        .on_click(
                                            cx.listener(|panel, _, _, cx| {
                                                panel.step_find(true, cx)
                                            }),
                                        ),
                                    ),
                                ),
                        ),
                )
                .into_any_element(),
        )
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
        let now = queue_now(cx);
        self.ask(cx, |state| state.clear_upcoming(now));
        // The initiating panel can already be closed at expiry. Wake the remaining
        // queue views once, even when playback is paused and nothing else redraws them.
        let timer = cx
            .background_executor()
            .timer(Duration::from_secs_f64(UNDO_WINDOW_SECONDS));
        cx.spawn(async move |_, cx| {
            timer.await;
            cx.refresh();
        })
        .detach();
    }

    fn begin_shuffle(&mut self, cx: &mut Context<Self>) {
        self.find = None;
        let queue = self.state.read(cx).queue();
        let seed = goosic_shell_support::playback::random_index(usize::MAX) as u64;
        self.shuffle_draft = PinnedShuffleDraft::new(&queue, seed);
        self.shuffle_changed = false;
        cx.notify();
    }

    fn pin(&mut self, entry: u64, cx: &mut Context<Self>) {
        let queue = self.state.read(cx).queue();
        if let Some(draft) = &mut self.shuffle_draft {
            if draft.matches(&queue) {
                draft.toggle_pin(entry);
            }
        }
        cx.notify();
    }

    fn preview_shuffle(&mut self, cx: &mut Context<Self>) {
        let queue = self.state.read(cx).queue();
        if let Some(draft) = &mut self.shuffle_draft {
            if draft.matches(&queue) {
                draft.make_preview();
            }
        }
        cx.notify();
    }

    fn apply_shuffle(&mut self, cx: &mut Context<Self>) {
        if let Some(draft) = self.shuffle_draft.take() {
            self.shuffle_changed = !self.state.update(cx, |state, cx| {
                let applied = state.apply_pinned_shuffle(&draft);
                cx.notify();
                applied
            });
        }
        cx.notify();
    }

    fn row(&self, index: usize, scale: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let state = self.state.read(cx);
        let preview = self
            .shuffle_draft
            .as_ref()
            .and_then(PinnedShuffleDraft::preview);
        let Some((entry, track, row_count)) = state.queue_row(index, preview) else {
            return div().into_any_element();
        };
        let queue = state.queue_controls();
        let current = queue.current == Some(index);
        let mut row = ListRow::new(("queue-row", entry), track.title.clone())
            .subtitle(track.artist.clone())
            .artwork(track_cover(track, Size::ROW_ARTWORK, scale), false)
            .explicit(track.explicit)
            .selected(current)
            .position(index + 1, row_count);
        if !self.immersive {
            row = row.small();
        }
        // The editor is explicitly a selection/preview surface, not a
        // playback surface. Neither a pin click nor a preview row can start music.
        if let Some(draft) = &self.shuffle_draft {
            let pinned = draft.is_pinned(entry);
            row = row.selected(current || pinned);
            if draft.can_pin(entry) {
                row = row
                    .trailing(if pinned { "Pinned" } else { "Pin" })
                    .on_click(cx.listener(move |panel, _, _, cx| panel.pin(entry, cx)));
            } else if pinned {
                row = row.trailing("Pinned");
            } else if current {
                row = row.trailing_icon(Icon::VolumeHigh);
            } else {
                row = row.trailing(track.duration.clone());
            }
            return div()
                .id(("queue-item", entry))
                .debug_selector(move || format!("pin-shuffle-row-{entry}"))
                .w_full()
                .px(MARGIN)
                .py(if self.immersive { px(2.) } else { px(6.) })
                .child(row)
                .into_any_element();
        }
        row = row.song().on_click(cx.listener(move |panel, _, _, cx| {
            panel.ask(cx, |state| state.jump_to(entry));
        }));
        row = if current {
            row.trailing_icon(Icon::VolumeHigh)
        } else if self.immersive {
            row.trailing_icon(Icon::Reorder)
        } else {
            row.trailing(track.duration.clone())
        };
        let found = self
            .find
            .as_ref()
            .and_then(|find| find.matches.current())
            .is_some_and(|(_, id)| id == entry);
        let dragged = Dragged {
            entry,
            title: track.title.clone().into(),
        };
        let over = cx.global::<Theme>().colors.fill_strong;
        let group = SharedString::from(format!("queue-line-{entry}"));
        div()
            .id(("queue-item", entry))
            .when(current, |item| {
                item.debug_selector(|| "queue-current-entry".into())
            })
            .relative()
            .w_full()
            .px(MARGIN)
            .py(if self.immersive { px(2.) } else { px(6.) })
            .when(self.immersive && index + 1 < queue.len, |item| {
                item.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(MARGIN + Space::S * 2. + Size::ROW_ARTWORK)
                        .right(MARGIN)
                        .h(px(1.))
                        .bg(cx.global::<Theme>().colors.hairline),
                )
            })
            .on_drag(dragged, |dragged, _, _, cx| {
                let dragged = dragged.clone();
                cx.new(|_| dragged)
            })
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
            // The whole line, gaps included, takes a drop. Its fills are the row's shape.
            .group(group.clone())
            .child(
                div()
                    .relative()
                    .rounded(Radius::ROW)
                    // The find marker is not the playback selection. The actual current song
                    // alone keeps its speaker glyph and selected accessibility state.
                    .when(found, |fill| {
                        fill.bg(cx.global::<Theme>().colors.fill_strong).child(
                            div()
                                .debug_selector(|| "queue-found-marker".into())
                                .absolute()
                                .left(px(2.))
                                .top(Space::S)
                                .bottom(Space::S)
                                .w(px(2.))
                                .rounded_full()
                                .bg(cx.global::<Theme>().colors.accent),
                        )
                    })
                    .group_drag_over::<Dragged>(group, move |fill| fill.bg(over))
                    .child(with_menu(
                        row,
                        Kind::Song(
                            Box::new(track.clone()),
                            From::Queue(entry, Some(cx.entity().downgrade())),
                        ),
                        &self.choose,
                    )),
            )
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
            .is_some_and(|deadline| queue_now(cx) < deadline);
        if self
            .shuffle_draft
            .as_ref()
            .is_some_and(|draft| !draft.matches(&queue))
        {
            self.shuffle_draft = None;
            self.shuffle_changed = true;
        }
        self.refresh_find(&queue, cx);
        // Keep the menu's entry-keyed focus alive during the very next virtualization pass.
        // Run after Find's refresh so its older match does not override this explicit reveal.
        if let Some((entry, revision)) = self.reveal.take() {
            if queue.revision == revision
                && self.shuffle_draft.is_none()
                && !self.state.read(cx).changing_account()
            {
                if let Some(index) = queue.entries.iter().position(|id| *id == entry) {
                    self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                }
            }
        }
        let count = queue.entries.len();
        let scale = window.scale_factor();
        let list = if count == 0 {
            const EMPTY_TITLE: &str = "Queue is empty";
            const EMPTY_DETAIL: &str = "Choose a song or video to start a queue.";
            // Every parent already reserves the space its own controls need. Center
            // these words in the actual remaining pane, not in a nominal tall pane
            // with an extra phantom player inset (which could clip a short mini).
            div()
                .debug_selector(|| "queue-empty-viewport".into())
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px(Space::XL)
                .child(
                    div()
                        .id("queue-empty-content")
                        .debug_selector(|| "queue-empty-content".into())
                        .role(gpui::Role::Status)
                        .aria_label(format!("{EMPTY_TITLE}. {EMPTY_DETAIL}"))
                        .flex_none()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(Space::S)
                        .child(
                            div()
                                .debug_selector(|| "queue-empty-icon".into())
                                .size(px(36.))
                                .flex_none()
                                .child(
                                    icon(Icon::Queue)
                                        .size(px(36.))
                                        .text_color(theme.colors.text_tertiary),
                                ),
                        )
                        .child(
                            div()
                                .debug_selector(|| "queue-empty-title".into())
                                .flex_none()
                                .max_w_full()
                                .text_size(title.size)
                                .line_height(title.line_height)
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_center()
                                .child(EMPTY_TITLE),
                        )
                        .child(
                            div()
                                .debug_selector(|| "queue-empty-detail".into())
                                .flex_none()
                                .max_w_full()
                                .text_size(small.size)
                                .line_height(small.line_height)
                                .text_color(small.color)
                                .text_center()
                                .child(EMPTY_DETAIL),
                        ),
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
                    .px(MARGIN)
                    .pb(Space::S)
                    .gap(Space::S)
                    .child(
                        div().flex().items_center().justify_between()
                            .child(div().id("queue-title").role(gpui::Role::Heading)
                                .aria_level(2).aria_label("Up Next").text_size(title.size)
                                .line_height(title.line_height).font_weight(title.weight).child("Up Next"))
                            .child(div().flex().items_center()
                                .when(self.can_reveal_current(&queue, cx), |actions| actions.child(
                                    div().debug_selector(|| "show-current-song".into()).child(
                                        Button::new("show-current-song", "Show current song")
                                            .style(goosic_gpui_kit::ButtonStyle::Plain)
                                            .on_click(cx.listener(|panel, _, _, cx| panel.reveal_current(cx))))))
                                .when(count > 0 && self.shuffle_draft.is_none() && !self.state.read(cx).changing_account(), |actions| {
                                    let open = self.find.is_some();
                                    actions.child(div().debug_selector(|| "toggle-queue-find".into()).child(
                                        IconButton::new("toggle-queue-find", if open { Icon::Close } else { Icon::Search },
                                            if open { "Close find in queue" } else { "Find in queue" })
                                            .selected(open).on_click(cx.listener(|panel, _, window, cx| panel.toggle_find(window, cx)))))
                                })),
                    )
                    .children(self.find_controls(&theme, cx))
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
                            .when(self.shuffle_changed, |header| {
                                header.child(div().text_size(small.size).text_color(small.color)
                                    .child("Queue changed. Start a new shuffle preview."))
                            })
                            .when_some(self.shuffle_draft.as_ref(), |header, draft| {
                                let previewing = draft.preview().is_some();
                                header
                                    .child(div().text_size(small.size).text_color(small.color)
                                        .child(if previewing {
                                            "Preview • Music continues in the original order until applied."
                                        } else {
                                            "Select upcoming songs to keep in their slots."
                                        }))
                                    .child(div().flex().gap(Space::S)
                                        .child(div().debug_selector(|| "pinned-shuffle-primary".into()).child(if previewing {
                                            Button::new("apply-pinned-shuffle", "Apply")
                                                .on_click(cx.listener(|panel, _, _, cx| panel.apply_shuffle(cx)))
                                        } else {
                                            Button::new("preview-pinned-shuffle", "Preview")
                                                .disabled(!draft.can_preview())
                                                .on_click(cx.listener(|panel, _, _, cx| panel.preview_shuffle(cx)))
                                        }))
                                        .child(div().debug_selector(|| "pinned-shuffle-cancel".into())
                                            .child(Button::new("cancel-pinned-shuffle", "Cancel")
                                            .on_click(cx.listener(|panel, _, _, cx| {
                                                panel.shuffle_draft = None;
                                                cx.notify();
                                            })))))
                            })
                            .when(self.shuffle_draft.is_none(), |header| {
                                header.child(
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
                                                let now = queue_now(cx);
                                                panel.ask(cx, |state| state.undo_clear(now));
                                            }),
                                        ))
                                    }),
                                )
                                .when(PinnedShuffleDraft::available(&queue), |header| {
                                    header.child(div().debug_selector(|| "pin-and-shuffle".into())
                                        .child(Button::new("pin-and-shuffle", "Pin & Shuffle")
                                        .icon(Icon::Shuffle)
                                        .on_click(cx.listener(|panel, _, _, cx| panel.begin_shuffle(cx)))))
                                })
                            })
                    }),
            )
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use goosic_shell_support::catalog::Track;
    use gpui::{size, Modifiers, TestAppContext, VisualTestContext};

    use super::*;

    fn press(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn undo_expires_in_a_later_window_after_the_originator_closes(cx: &mut TestAppContext) {
        let button_visible = |cx: &mut VisualTestContext| {
            let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
            let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .any(|node| node["aria"]["role"] == "Button" && node["aria"]["label"] == "Undo")
        };
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            for id in ["first", "next"] {
                state.enqueue(
                    Track {
                        id: id.into(),
                        video_id: id.into(),
                        title: id.into(),
                        subtitle: String::new(),
                        artist: String::new(),
                        artist_id: None,
                        album: String::new(),
                        album_id: None,
                        duration: String::new(),
                        explicit: false,
                        is_video: false,
                        thumbnail: None,
                    },
                    false,
                );
            }
            state.take_orders();
        });
        let mut other_app = cx.clone();
        let (main, main_cx) =
            cx.add_window_view(|_, _| QueuePanel::new(state.clone(), Rc::new(|_, _, _| {})));
        main_cx
            .background_executor
            .advance_clock(Duration::from_secs(60));
        main.update(main_cx, |panel, cx| panel.clear(cx));
        main_cx.run_until_parked();
        main_cx
            .background_executor
            .advance_clock(Duration::from_secs(9));
        let (_mini, mini_cx) =
            other_app.add_window_view(|_, _| QueuePanel::new(state, Rc::new(|_, _, _| {})));
        mini_cx.simulate_accessibility_activation();
        assert!(
            button_visible(mini_cx),
            "still usable nine seconds after Clear"
        );
        main_cx.update(|window, _| window.remove_window());
        drop(main);
        mini_cx
            .background_executor
            .advance_clock(Duration::from_secs(1));
        mini_cx.run_until_parked();
        assert!(
            !button_visible(mini_cx),
            "must disappear at the shared deadline"
        );
    }

    #[gpui::test]
    fn finding_duplicate_entries_reveals_them_without_choosing_or_moving_them(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            for i in 0..32 {
                state.enqueue(
                    Track {
                        id: format!("id-{i}"),
                        video_id: format!("id-{i}"),
                        title: if i == 20 || i == 30 {
                            "Quiet Water".into()
                        } else {
                            format!("Stone {i}")
                        },
                        artist: "Archive".into(),
                        subtitle: String::new(),
                        artist_id: None,
                        album: String::new(),
                        album_id: None,
                        duration: String::new(),
                        explicit: false,
                        is_video: false,
                        thumbnail: None,
                    },
                    false,
                );
            }
            state.take_orders();
        });
        let before = state.read_with(cx, |s, _| s.queue());
        let (view, cx) =
            cx.add_window_view(|_, _| QueuePanel::new(state.clone(), Rc::new(|_, _, _| {})));
        cx.simulate_resize(size(px(320.), px(610.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("queue-found-marker").is_none());
        press(cx, "toggle-queue-find");
        cx.simulate_keystrokes("q u i e t space a r c h");
        cx.run_until_parked();
        let current = |cx: &mut VisualTestContext| {
            view.read_with(cx, |v, _| v.find.as_ref().and_then(|f| f.matches.current()))
        };
        assert_eq!(current(cx), Some((20, before.entries[20])));
        assert!(
            cx.debug_bounds("queue-found-marker").is_some(),
            "first offscreen hit was scrolled into view"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(current(cx), Some((30, before.entries[30])));
        assert!(
            cx.debug_bounds("queue-found-marker").is_some(),
            "Enter reveals the next duplicate, not the first occurrence"
        );
        press(cx, "queue-find-prev");
        assert_eq!(current(cx), Some((20, before.entries[20])));
        press(cx, "toggle-queue-find");
        assert!(view.read_with(cx, |v, _| v.find.is_none()));
        assert!(cx.debug_bounds("queue-found-marker").is_none());
        assert_eq!(
            state.read_with(cx, |s, _| s.queue()),
            before,
            "scrolling is not selecting or reordering"
        );
        state.update(cx, |s, _| {
            assert!(
                s.take_orders().is_empty(),
                "finding must not request playback"
            )
        });
    }

    #[gpui::test]
    fn show_current_song_reveals_the_exact_occurrence_without_changing_playback(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            for i in 0..48 {
                let duplicate = i == 0 || i == 47;
                state.enqueue(
                    Track {
                        id: format!("occurrence-{i}"),
                        video_id: if duplicate {
                            "same-recording".into()
                        } else {
                            format!("recording-{i}")
                        },
                        title: if duplicate {
                            "Quiet Water".into()
                        } else {
                            format!("Song {i}")
                        },
                        artist: "Archive".into(),
                        subtitle: String::new(),
                        artist_id: None,
                        album: String::new(),
                        album_id: None,
                        duration: String::new(),
                        explicit: false,
                        is_video: false,
                        thumbnail: None,
                    },
                    false,
                );
            }
            state.take_orders();
        });
        let before = state.read_with(cx, |state, _| state.queue());
        let (panel, cx) =
            cx.add_window_view(|_, _| QueuePanel::new(state.clone(), Rc::new(|_, _, _| {})));
        // Narrow mini-player panel: the new action shares the existing header.
        cx.simulate_resize(size(px(280.), px(510.)));
        cx.run_until_parked();
        let show = cx.debug_bounds("show-current-song").unwrap();
        let find = cx.debug_bounds("toggle-queue-find").unwrap();
        for bounds in [show, find] {
            assert!(bounds.origin.x >= px(0.));
            assert!(bounds.origin.x + bounds.size.width <= px(280.));
            assert!(bounds.size.width >= Size::MIN_HIT_TARGET);
        }
        assert!(show.origin.x + show.size.width <= find.origin.x);
        assert!(cx.debug_bounds("queue-current-entry").is_some());
        press(cx, "toggle-queue-find");
        assert!(cx.debug_bounds("show-current-song").is_none());
        cx.simulate_keystrokes("q u i e t");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("queue-current-entry").is_none());
        press(cx, "toggle-queue-find");
        // Mouse and keyboard both return to the selected occurrence, not the other identical song.
        press(cx, "show-current-song");
        assert!(cx.debug_bounds("queue-current-entry").is_some());
        let focus = cx.update(|window, app| window.focused(app).unwrap());
        panel.update(cx, |panel, cx| {
            panel.reveal_entry(*before.entries.last().unwrap(), cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("queue-current-entry").is_none());
        assert!(cx.update(|window, _| focus.is_focused(window)));
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("queue-current-entry").is_some());
        press(cx, "pin-and-shuffle");
        assert!(cx.debug_bounds("show-current-song").is_none());
        press(cx, "pinned-shuffle-cancel");
        assert!(cx.debug_bounds("show-current-song").is_some());
        state.update(cx, |state, _| {
            assert_eq!(state.queue(), before);
            assert!(state.take_orders().is_empty());
        });
    }

    #[gpui::test]
    fn preview_and_apply_from_up_next_do_not_choose_a_song(cx: &mut TestAppContext) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            for id in ["alpha", "bravo", "charlie", "delta", "echo"] {
                state.enqueue(
                    Track {
                        id: id.into(),
                        video_id: id.into(),
                        title: id.into(),
                        subtitle: String::new(),
                        artist: String::new(),
                        artist_id: None,
                        album: String::new(),
                        album_id: None,
                        duration: "3:00".into(),
                        explicit: false,
                        is_video: false,
                        thumbnail: None,
                    },
                    false,
                );
            }
            state.take_orders();
        });
        let before = state.read_with(cx, |state, _| state.queue());
        let (panel, cx) =
            cx.add_window_view(|_, _| QueuePanel::new(state.clone(), Rc::new(|_, _, _| {})));
        cx.simulate_resize(size(px(320.), px(600.)));
        cx.run_until_parked();
        press(cx, "pin-and-shuffle");
        press(cx, "pin-shuffle-row-2");
        assert!(panel.read_with(cx, |panel, _| panel
            .shuffle_draft
            .as_ref()
            .unwrap()
            .is_pinned(2)));
        press(cx, "pinned-shuffle-primary");
        let preview = panel.read_with(cx, |panel, _| {
            panel
                .shuffle_draft
                .as_ref()
                .unwrap()
                .preview()
                .unwrap()
                .to_vec()
        });
        assert_eq!(state.read_with(cx, |state, _| state.queue()), before);
        press(cx, "pinned-shuffle-primary");
        assert_eq!(
            state.read_with(cx, |state, _| state.queue().entries),
            preview
        );
        assert_eq!(preview[1], before.entries[1]);
        state.update(cx, |state, _| {
            assert!(!state
                .take_orders()
                .iter()
                .any(|order| matches!(order, goosic_gpui::state::Order::Play(_))));
        });
        press(cx, "pin-and-shuffle");
        press(cx, "pinned-shuffle-cancel");
        assert!(panel.read_with(cx, |panel, _| panel.shuffle_draft.is_none()));
        assert_eq!(
            state.read_with(cx, |state, _| state.queue().entries),
            preview
        );
    }
}

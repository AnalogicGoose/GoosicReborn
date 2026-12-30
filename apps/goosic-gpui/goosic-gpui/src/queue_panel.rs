//! Up Next: every song in the queue, in the order it plays, beside the page (NativeMacQueuePanel).
//! A press plays from there; dragging, Alt+Up and Alt+Down, or a row's menu move a song.

mod find_matches;

use std::ops::Range;
use std::time::{Duration, Instant};

use goosic_gpui::state::ShellState;
use goosic_gpui_kit::motion::{arrive, placed};
use goosic_gpui_kit::{
    icon, Button, Icon, IconButton, ListRow, Origin, Radius, Size, Space, TextField,
    TextFieldEvent, TextRole, Theme,
};
use goosic_shell_support::queue::{PlayNext, UNDO_WINDOW_SECONDS};
use gpui::{
    div, prelude::*, px, uniform_list, Context, Entity, Keystroke, ScrollStrategy, SharedString,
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
    find: Option<Find>,
    /// The row the pointer is on, which shows its buttons.
    pointed: Option<u64>,
    /// The rows in view, as the list was last drawn.
    visible: Range<usize>,
    /// Which way the playing song lies, once it is scrolled out of view.
    away: Option<Icon>,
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
            find: None,
            pointed: None,
            visible: 0..0,
            away: None,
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

    fn reveal_current(&mut self, cx: &mut Context<Self>) {
        let current = self.state.read(cx).queue_current_entry();
        if let Some(entry) = current {
            self.reveal_entry(entry, cx);
        }
    }

    /// Looks at what the list has just drawn: the way back is offered only while the playing song
    /// is out of view.
    fn look(&mut self, cx: &mut Context<Self>) {
        let away = self
            .state
            .read(cx)
            .queue_controls()
            .current
            .and_then(|at| match at {
                at if self.visible.is_empty() || self.visible.contains(&at) => None,
                at if at < self.visible.start => Some(Icon::ChevronUp),
                _ => Some(Icon::ChevronDown),
            });
        if self.away != away {
            self.away = away;
            cx.notify();
        }
    }

    /// Typing while the list is open finds a song in it. Says whether the key was taken.
    pub fn typed(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let held = &key.modifiers;
        let text = key.key_char.as_deref().filter(|text| {
            !text.is_empty() && !text.chars().any(|c| c.is_whitespace() || c.is_control())
        });
        let Some(text) = text else {
            return false;
        };
        if held.control || held.platform || held.function || self.typing(window, cx) {
            return false;
        }
        if self.find.is_none() {
            self.open_find(window, cx);
        }
        let Some(find) = &self.find else {
            return false;
        };
        let field = find.field.clone();
        window.focus(&field.read(cx).focus_handle(), cx);
        field.update(cx, |field, cx| {
            field.set_text(format!("{}{text}", field.text()), cx)
        });
        cx.notify();
        true
    }

    pub(crate) fn typing(&self, window: &Window, cx: &gpui::App) -> bool {
        self.find
            .as_ref()
            .is_some_and(|find| find.field.read(cx).focus_handle().is_focused(window))
    }

    pub(crate) fn reveal_entry(&mut self, entry: u64, cx: &mut Context<Self>) {
        self.reveal = Some((entry, self.state.read(cx).queue_revision()));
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

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.changing_account() || state.queue_controls().len == 0 {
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

    fn refresh_find(&mut self, cx: &gpui::App) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let state = self.state.read(cx);
        if state.queue_controls().len == 0
            || state.changing_account()
            || find.epoch != state.accounts.as_ref().map(|a| a.epoch)
            || find.profile.as_deref() != state.account().map(|a| a.webkit_profile_id.as_str())
        {
            self.find = None;
            return;
        }
        let changed = find.matches.refresh(
            find.field.read(cx).text(),
            state.queue_revision(),
            state.queue_entries().enumerate().filter_map(|(i, entry)| {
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
        self.refresh_find(cx);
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
                                )
                                .child(
                                    div().debug_selector(|| "queue-find-close".into()).child(
                                        IconButton::new(
                                            "queue-find-close",
                                            Icon::Close,
                                            "Close find in queue",
                                        )
                                        .on_click(
                                            cx.listener(|panel, _, window, cx| {
                                                panel.close_find(window, cx)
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
            let place = state.queue_entries().position(|one| one == entry);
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

    /// A rendered drop target names an occurrence, not its position in an old queue.
    fn drop_onto(&self, source: u64, target: u64, cx: &mut Context<Self>) {
        self.ask(cx, |state| {
            let to = state.queue_entries().position(|entry| entry == target);
            if let Some(to) = to {
                // Keep the existing move semantics, but only to the live target's index.
                state.move_in_queue(source, to);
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

    /// A song that is moved, or whose neighbours are, slides to its new place.
    fn placed_row(&self, index: usize, scale: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let row = self.row(index, scale, cx);
        match self.state.read(cx).queue_row(index) {
            Some((entry, ..)) => placed(("queue-place", entry), index, row).into_any_element(),
            None => row,
        }
    }

    fn row(&self, index: usize, scale: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let state = self.state.read(cx);
        let Some((entry, track, row_count)) = state.queue_row(index) else {
            return div().into_any_element();
        };
        let queue = state.queue_controls();
        let current = queue.current == Some(index);
        let origin = Origin::default();
        let mut row = ListRow::new(("queue-row", entry), track.title.clone())
            .origin(&origin)
            .subtitle(track.artist.clone())
            .artwork(track_cover(track, Size::ROW_ARTWORK, scale), false)
            .explicit(track.explicit)
            .selected(current)
            .position(index + 1, row_count);
        if !self.immersive {
            row = row.small();
        }
        row = row.song().on_click(cx.listener(move |panel, _, _, cx| {
            panel.ask(cx, |state| state.jump_to(entry));
        }));
        let pointed = self.pointed == Some(entry) && !cx.has_active_drag();
        if pointed && !current {
            if PlayNext::capture(&state.queue(), entry).is_some() {
                row = row.action(
                    Icon::Next,
                    "Play Next",
                    cx.listener(move |panel, _, _, cx| {
                        panel.ask(cx, |state| state.play_entry_next(entry));
                    }),
                );
            }
            row = row.action(
                Icon::Close,
                "Remove from Up Next",
                cx.listener(move |panel, _, _, cx| {
                    panel.ask(cx, |state| state.remove_from_queue(entry));
                }),
            );
        }
        row = if current {
            row.trailing_icon(Icon::VolumeHigh)
        } else if pointed && !self.immersive {
            row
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
            .on_hover(cx.listener(move |panel, over: &bool, _, cx| {
                let left = panel.pointed == Some(entry);
                if *over || left {
                    panel.pointed = over.then_some(entry);
                    cx.notify();
                }
            }))
            .on_drag(dragged, |dragged, _, _, cx| {
                let dragged = dragged.clone();
                cx.new(|_| dragged)
            })
            .on_drop(cx.listener(move |panel, dragged: &Dragged, _, cx| {
                panel.drop_onto(dragged.entry, entry, cx);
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
                        &origin,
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
        self.refresh_find(cx);
        // Keep the menu's entry-keyed focus alive during the very next virtualization pass.
        // Run after Find's refresh so its older match does not override this explicit reveal.
        if let Some((entry, revision)) = self.reveal.take() {
            if queue.revision == revision && !self.state.read(cx).changing_account() {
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
                cx.processor(move |panel, range: Range<usize>, _, cx| {
                    panel.visible = range.clone();
                    range
                        .map(|index| panel.placed_row(index, scale, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .pb(Space::L)
            .into_any_element()
        };
        let plain = goosic_gpui_kit::ButtonStyle::Plain;
        let back = self
            .away
            .filter(|_| count > 0 && self.find.is_none())
            .map(|way| {
                div().debug_selector(|| "show-current-song".into()).child(
                    IconButton::new("show-current-song", way, "Show the playing song")
                        .on_click(cx.listener(|panel, _, _, cx| panel.reveal_current(cx))),
                )
            });
        let clear = if undo {
            Some(
                Button::new("undo-clear", "Undo").on_click(cx.listener(|panel, _, _, cx| {
                    let now = queue_now(cx);
                    panel.ask(cx, |state| state.undo_clear(now));
                })),
            )
        } else {
            queue.can_clear.then(|| {
                Button::new("clear-queue", "Clear")
                    .on_click(cx.listener(|panel, _, _, cx| panel.clear(cx)))
            })
        }
        .map(|button| button.style(plain));
        let panel = cx.entity().downgrade();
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
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            // As tall with a button as without, so that nothing under it moves.
                            .min_h(Size::MIN_HIT_TARGET)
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
                            .child(div().flex().items_center().children(back).children(clear)),
                    )
                    .children(
                        self.find_controls(&theme, cx)
                            .map(|find| arrive("queue-find-comes", px(-10.), find).as_tab()),
                    )
                    // Where the queue came from, then how much is left.
                    .when(count > 0, |header| {
                        header.child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .text_color(small.color)
                                .truncate()
                                .child(queue.up_next_text.clone()),
                        )
                    }),
            )
            .child(list)
            .child(
                gpui::canvas(
                    |_, _, _| {},
                    move |_, _, _, cx| {
                        // A window ignores a change made while it draws, so it waits for the end.
                        cx.defer(move |cx| {
                            let _ = panel.update(cx, |panel, cx| panel.look(cx));
                        });
                    },
                )
                .absolute(),
            )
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

    fn type_a_letter(panel: &Entity<QueuePanel>, letter: &'static str, cx: &mut VisualTestContext) {
        let key = Keystroke {
            key_char: Some(letter.into()),
            ..Keystroke::parse(letter).unwrap()
        };
        assert!(panel.update_in(cx, |panel, window, cx| panel.typed(&key, window, cx)));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn pointing_at_a_song_offers_to_play_it_next_or_take_it_out(cx: &mut TestAppContext) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            for id in ["a", "b", "c", "d"] {
                state.enqueue(song(id), false);
            }
            state.take_orders();
        });
        let before = state.read_with(cx, |state, _| state.queue().entries);
        let (_, cx) =
            cx.add_window_view(|_, _| QueuePanel::new(state.clone(), Rc::new(|_, _, _| {})));
        cx.simulate_resize(size(px(320.), px(610.)));
        cx.run_until_parked();
        let row = |cx: &mut VisualTestContext, at: f32| {
            let first = cx.debug_bounds("queue-current-entry").unwrap();
            gpui::point(first.center().x, first.center().y + first.size.height * at)
        };
        let labels = |cx: &mut VisualTestContext| {
            let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
            (
                json.contains("Play Next"),
                json.contains("Remove from Up Next"),
            )
        };
        cx.simulate_accessibility_activation();
        for (at, offered) in [
            (0., (false, false)),
            (1., (false, true)),
            (3., (true, true)),
        ] {
            let to = row(cx, at);
            cx.simulate_mouse_move(to, None, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(labels(cx), offered, "row {at}");
        }
        // The last button takes the song out; the one before it plays it next.
        let last = row(cx, 3.);
        let play = gpui::point(px(320.) - MARGIN - Space::S - px(42.), last.y);
        cx.simulate_click(play, Modifiers::none());
        cx.run_until_parked();
        let wanted = vec![before[0], before[3], before[1], before[2]];
        assert_eq!(
            state.read_with(cx, |state, _| state.queue().entries),
            wanted
        );
        let remove = gpui::point(px(320.) - MARGIN - Space::S - px(14.), row(cx, 1.).y);
        cx.simulate_mouse_move(remove, None, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_click(remove, Modifiers::none());
        cx.run_until_parked();
        state.update(cx, |state, _| {
            assert_eq!(state.queue().entries, [before[0], before[1], before[2]]);
            assert!(!state
                .take_orders()
                .iter()
                .any(|order| matches!(order, goosic_gpui::state::Order::Play(_))));
        });
    }

    fn song(id: &str) -> Track {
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
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    #[gpui::test]
    fn stale_drop_target_tracks_the_exact_live_queue_occurrence(cx: &mut TestAppContext) {
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let state = cx.new(|_| ShellState::default());
        state.update(cx, |state, _| {
            for id in [
                "playing",
                "duplicate",
                "remove",
                "duplicate",
                "drag",
                "tail",
            ] {
                state.enqueue(song(id), false);
            }
            state.take_orders();
        });
        let entries = state.read_with(cx, |state, _| state.queue().entries);
        let (playing, first, removed, target, source, tail) = (
            entries[0], entries[1], entries[2], entries[3], entries[4], entries[5],
        );
        let (panel, cx) =
            cx.add_window_view(|_, _| QueuePanel::new(state.clone(), Rc::new(|_, _, _| {})));
        cx.run_until_parked();

        // The second occurrence of the same song was the target when the row was drawn.
        // A changed queue now has that target at a different position.
        state.update(cx, |state, _| state.remove_from_queue(removed));
        panel.update(cx, |panel, cx| panel.drop_onto(source, target, cx));
        assert_eq!(
            state.read_with(cx, |state, _| state.queue().entries),
            [playing, first, source, target, tail]
        );

        // An independent reorder can move that same target farther down. A drop still
        // uses its live index and never finds the other copy by track title/video ID.
        state.update(cx, |state, _| state.move_in_queue(target, 4));
        panel.update(cx, |panel, cx| panel.drop_onto(first, target, cx));
        assert_eq!(
            state.read_with(cx, |state, _| state.queue().entries),
            [playing, source, tail, target, first]
        );

        // If the target went away before release, nothing else is a valid destination.
        state.update(cx, |state, _| state.remove_from_queue(target));
        let before = state.read_with(cx, |state, _| state.queue());
        panel.update(cx, |panel, cx| panel.drop_onto(source, target, cx));
        assert_eq!(state.read_with(cx, |state, _| state.queue()), before);
        assert!(!state
            .update(cx, |state, _| state.take_orders().iter().any(|order| {
                matches!(order, goosic_gpui::state::Order::Play(_))
            })));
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
                        unavailable: false,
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
                        unavailable: false,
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
        type_a_letter(&view, "q", cx);
        cx.simulate_keystrokes("u i e t space a r c h");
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
        press(cx, "queue-find-close");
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
                        unavailable: false,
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
        assert!(cx.debug_bounds("queue-current-entry").is_some());
        assert!(
            cx.debug_bounds("show-current-song").is_none(),
            "no way back while the song is in view"
        );
        type_a_letter(&panel, "q", cx);
        cx.simulate_keystrokes("u i e t");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("queue-current-entry").is_none());
        assert!(cx.debug_bounds("show-current-song").is_none());
        press(cx, "queue-find-close");
        let show = cx.debug_bounds("show-current-song").unwrap();
        assert!(show.origin.x >= px(0.) && show.right() <= px(280.));
        assert!(show.size.width >= Size::MIN_HIT_TARGET);
        // Mouse and keyboard both return to the selected occurrence, not the other identical song.
        press(cx, "show-current-song");
        assert!(cx.debug_bounds("queue-current-entry").is_some());
        assert!(cx.debug_bounds("show-current-song").is_none());
        panel.update(cx, |panel, cx| {
            panel.reveal_entry(*before.entries.last().unwrap(), cx)
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("queue-current-entry").is_none());
        assert!(cx.debug_bounds("show-current-song").is_some());
        state.update(cx, |state, _| {
            assert_eq!(state.queue(), before);
            assert!(state.take_orders().is_empty());
        });
    }
}

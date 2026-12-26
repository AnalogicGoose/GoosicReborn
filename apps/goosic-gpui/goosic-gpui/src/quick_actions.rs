//! A window-local, keyboard-first index of existing Goosic commands. No new playback authority,
//! background key capture, or network search: an action goes through the main shell's handlers.

mod chord;

use std::rc::Rc;

use crate::shell::Shell;
use goosic_gpui::state::{Section, ShellState};
use goosic_gpui_kit::keys::{FocusNext, FocusPrevious};
use goosic_gpui_kit::{
    glass_surface, icon, Glass, Icon, Radius, Space, TextField, TextFieldEvent, TextRole, Theme,
};
use gpui::{
    actions, deferred, div, prelude::*, px, App, Context, Entity, KeyBinding, Role, ScrollHandle,
    Subscription, Window,
};

use crate::player::Player;
use crate::shortcuts::{shortcut, Shortcut};
use crate::workspace_layout::FullPlayerStart;

const CONTEXT: &str = "GoosicQuickActions";
actions!(goosic_quick_actions, [MoveDown, MoveUp]);

pub fn init(cx: &mut App) {
    // The shared FocusNext/Previous actions for Tab are handled by the palette card below.
    cx.bind_keys([
        KeyBinding::new("down", MoveDown, Some(CONTEXT)),
        KeyBinding::new("up", MoveUp, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sleep {
    Minutes(u64),
    End,
    Off,
}
impl Sleep {
    pub fn from_parts(minutes: Option<u64>, end: bool) -> Self {
        match (minutes, end) {
            (_, true) => Self::End,
            (Some(minutes), false) => Self::Minutes(minutes),
            (None, false) => Self::Off,
        }
    }
}

/// Both choices must change together, including when replacing an end-of-song timer with minutes.
pub fn set_sleep(sleep: Sleep, state: &Entity<ShellState>, player: &Entity<Player>, cx: &mut App) {
    state.update(cx, |state, cx| {
        state.set_sleep_at_end_of_song(sleep == Sleep::End);
        cx.notify();
    });
    let minutes = match sleep {
        Sleep::Minutes(minutes) => Some(minutes),
        _ => None,
    };
    player.update(cx, |player, cx| player.set_sleep_timer(minutes, cx));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Key(Shortcut),
    Focus(FullPlayerStart),
    Sleep(Sleep),
}

impl Action {
    pub fn available(self, state: &ShellState, player: &Player, cx: &App) -> bool {
        use Shortcut::*;
        match self {
            Self::Key(Toggle) => player.can_toggle(),
            Self::Key(Next | Previous) => {
                !state.queue().entries.is_empty() && state.can_change_track()
            }
            Self::Key(FullPlayer) | Self::Focus(_) | Self::Sleep(Sleep::End) => {
                player.song.is_some()
            }
            Self::Sleep(Sleep::Off) => player.sleep_timer(cx).1,
            _ => true,
        }
    }
}

/// The local search belongs to the view that actually had a Find field when the
/// palette opened. A changed account or page must not silently retarget it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum FindScope {
    Library(Section, uuid::Uuid),
    Playlist {
        route: String,
        id: String,
        account: Option<(u64, Option<String>, Option<String>)>,
    },
}

impl FindScope {
    pub(crate) fn current(state: &ShellState) -> Option<Self> {
        // While another page is loading there is no authoritative local field to target.
        if state.loading().is_some()
            || state.failed().is_some()
            || state.page.is_none()
            || state.changing_account()
        {
            return None;
        }
        if let Some((section, owner)) = Shell::library_scope(state) {
            return Some(Self::Library(section, owner));
        }
        Some(Self::Playlist {
            route: state.route.clone(),
            id: state.page_playlist()?.to_owned(),
            account: state.accounts.as_ref().map(|accounts| {
                (
                    accounts.epoch,
                    accounts.active_account_id.clone(),
                    state.account().map(|a| a.webkit_profile_id.clone()),
                )
            }),
        })
    }
}

struct Entry {
    action: Action,
    label: &'static str,
    aliases: &'static str,
    icon: Icon,
}

impl Entry {
    const fn key(key: Shortcut, label: &'static str, aliases: &'static str, icon: Icon) -> Self {
        Self {
            action: Action::Key(key),
            label,
            aliases,
            icon,
        }
    }
    const fn sleep(sleep: Sleep, label: &'static str, aliases: &'static str) -> Self {
        Self {
            action: Action::Sleep(sleep),
            label,
            aliases,
            icon: Icon::Timer,
        }
    }
    fn matches(&self, query: &str) -> bool {
        let words = format!("{} {}", self.label, self.aliases).to_lowercase();
        query
            .split_whitespace()
            .all(|term| words.contains(&term.to_lowercase()))
    }
}

const ENTRIES: &[Entry] = &[
    Entry::key(
        Shortcut::Search,
        "Search music",
        "find browse",
        Icon::Search,
    ),
    Entry::key(
        Shortcut::Find,
        "Find on this page",
        "local filter current library playlist",
        Icon::Search,
    ),
    Entry::key(
        Shortcut::UpNext,
        "Toggle Up Next",
        "queue show hide",
        Icon::Queue,
    ),
    Entry::key(
        Shortcut::Lyrics,
        "Toggle Lyrics",
        "words show hide",
        Icon::Lyrics,
    ),
    Entry::key(
        Shortcut::MiniPlayer,
        "Open Mini Player",
        "mini compact floating",
        Icon::MiniPlayer,
    ),
    Entry::key(
        Shortcut::FullPlayer,
        "Toggle Full Player",
        "fullscreen now playing",
        Icon::FullPlayer,
    ),
    Entry {
        action: Action::Focus(FullPlayerStart::Artwork),
        label: "Focus on artwork",
        aliases: "album cover full player",
        icon: Icon::Albums,
    },
    Entry {
        action: Action::Focus(FullPlayerStart::Lyrics),
        label: "Focus on lyrics",
        aliases: "words full player",
        icon: Icon::Lyrics,
    },
    Entry::key(Shortcut::Toggle, "Play / Pause", "resume stop", Icon::Pause),
    Entry::key(Shortcut::Next, "Next song", "skip track", Icon::Next),
    Entry::key(
        Shortcut::Previous,
        "Previous song",
        "back track",
        Icon::Previous,
    ),
    Entry::key(
        Shortcut::Mute,
        "Mute / Unmute",
        "volume sound",
        Icon::VolumeOff,
    ),
    Entry::key(
        Shortcut::Settings,
        "Open Settings",
        "preferences configuration",
        Icon::Settings,
    ),
    Entry::sleep(Sleep::Minutes(15), "Sleep in 15 minutes", "timer 15m"),
    Entry::sleep(Sleep::Minutes(30), "Sleep in 30 minutes", "timer 30m"),
    Entry::sleep(Sleep::Minutes(45), "Sleep in 45 minutes", "timer 45m"),
    Entry::sleep(Sleep::Minutes(60), "Sleep in 60 minutes", "timer hour 60m"),
    Entry::sleep(Sleep::End, "Sleep at end of this song", "timer end track"),
    Entry::sleep(Sleep::Off, "Turn off sleep timer", "cancel disable timer"),
];

type Finish = Rc<dyn Fn(Option<Action>, &mut Window, &mut App)>;

pub struct QuickActions {
    state: Entity<ShellState>,
    player: Entity<Player>,
    field: Entity<TextField>,
    selected: Option<Action>,
    scroll: ScrollHandle,
    finish: Finish,
    focused: bool,
    local_find: Option<FindScope>,
    _subscriptions: Vec<Subscription>,
}

impl QuickActions {
    pub(crate) fn new(
        state: Entity<ShellState>,
        player: Entity<Player>,
        finish: Finish,
        local_find: Option<FindScope>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field =
            cx.new(|cx| TextField::new(cx, "Find an action", "Search actions or shortcuts…"));
        let subscriptions = vec![
            cx.subscribe_in(
                &field,
                window,
                |palette, _, event, window, cx| match event {
                    TextFieldEvent::Changed(_) => {
                        palette.selected = None;
                        palette.scroll.set_offset(gpui::point(px(0.), px(0.)));
                        cx.notify();
                    }
                    TextFieldEvent::Submitted(_) => palette.run_selected(window, cx),
                    TextFieldEvent::Cancelled => (palette.finish)(None, window, cx),
                },
            ),
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe(&player, |_, _, cx| cx.notify()),
        ];
        Self {
            state,
            player,
            field,
            selected: None,
            scroll: ScrollHandle::new(),
            finish,
            focused: false,
            local_find,
            _subscriptions: subscriptions,
        }
    }

    pub fn take_focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.field.read(cx).focus_handle(), cx);
    }

    fn entries(&self, cx: &App) -> Vec<&'static Entry> {
        let query = self.field.read(cx).text();
        let mac = cfg!(target_os = "macos");
        let typed_key = chord::parse_query(query, mac);
        let state = self.state.read(cx);
        let current_find = self
            .local_find
            .as_ref()
            .is_some_and(|expected| FindScope::current(state).as_ref() == Some(expected));
        let mut entries: Vec<_> = ENTRIES
            .iter()
            .filter(|entry| {
                (entry.matches(query)
                    || typed_key
                        .as_ref()
                        .is_some_and(|key| chord::direct(entry.action, mac) == Some(key)))
                    && entry.action.available(state, self.player.read(cx), cx)
                    && (entry.action != Action::Key(Shortcut::Find) || current_find)
            })
            .collect();
        // Retain the existing empty-palette default and global Search aliases. A
        // nonempty query that matches both "Find" actions prefers the local one.
        if !query.trim().is_empty() && current_find {
            let at = |action| entries.iter().position(|entry| entry.action == action);
            if let (Some(search), Some(find)) = (
                at(Action::Key(Shortcut::Search)),
                at(Action::Key(Shortcut::Find)),
            ) {
                if search < find {
                    entries.swap(search, find);
                }
            }
        }
        entries
    }

    fn selected_index(&self, entries: &[&Entry]) -> Option<usize> {
        let selected = self
            .selected
            .and_then(|action| entries.iter().position(|entry| entry.action == action));
        // Do not turn a formerly highlighted local Find into some other command upon
        // account/page change. Return may run only a newly chosen or queried action.
        if self.selected == Some(Action::Key(Shortcut::Find)) {
            selected
        } else {
            selected.or_else(|| (!entries.is_empty()).then_some(0))
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let entries = self.entries(cx);
        if !entries.is_empty() {
            let index = self
                .selected_index(&entries)
                .map(|index| (index as isize + delta).rem_euclid(entries.len() as isize) as usize)
                .unwrap_or_else(|| if delta < 0 { entries.len() - 1 } else { 0 });
            self.selected = Some(entries[index].action);
            self.scroll.scroll_to_item(index);
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn tab_step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        // Context-less Tab bindings have the depth of the focused TextField, not
        // the outer palette context. Intercept the actual kit focus action on its
        // ancestor card, without changing Tab in any other window or control.
        if self.field.read(cx).focus_handle().is_focused(window) {
            self.step(delta, cx);
        } else {
            cx.propagate();
        }
    }

    fn run_selected(&self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.entries(cx);
        if let Some(index) = self.selected_index(&entries) {
            (self.finish)(Some(entries[index].action), window, cx);
        }
    }
}

/// GPUI has no Div builder for live regions. Its public subtree callback can
/// configure the *real* status node without injecting an extra accessibility
/// child or pretending that the highlighted button has text-field focus.
fn write_selection_status(node: &mut accesskit::Node, label: &str) {
    node.set_label(label);
    node.set_live(accesskit::Live::Polite);
    node.set_live_atomic();
}

impl Render for QuickActions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !std::mem::replace(&mut self.focused, true) {
            self.take_focus(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let entries = self.entries(cx);
        let selected = self.selected_index(&entries);
        // Remember a rendered local highlight even if it was the implicit first match.
        if selected.is_some_and(|index| entries[index].action == Action::Key(Shortcut::Find)) {
            self.selected = Some(Action::Key(Shortcut::Find));
        }
        let stale_find = self.selected == Some(Action::Key(Shortcut::Find)) && selected.is_none();
        // A stable status id and label reflect only the actual rendered selection or its
        // loss. In particular, a progress sample or redraw with unchanged selection must
        // not manufacture a new message. The description never includes the typed query.
        let selection_status = if let Some(index) = selected {
            format!("Selected: {}", entries[index].label)
        } else if stale_find {
            "This view changed. Select an action again.".into()
        } else {
            "No available actions match.".into()
        };
        let accessible_status = selection_status.clone();
        let heading = theme.text(TextRole::ShelfTitle);
        let detail = theme.text(TextRole::Secondary);
        let body = theme.text(TextRole::Body);
        let rows = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let active = selected == Some(index);
                let action = entry.action;
                let binding = chord::direct(action, cfg!(target_os = "macos"))
                    .map(|key| chord::hint(key, cfg!(target_os = "macos")));
                div()
                    // A filtered row may take another row's old position. The static,
                    // unique command label keeps its accessibility action with its command.
                    .id(entry.label)
                    .role(Role::Button)
                    .aria_label(entry.label)
                    .when_some(binding.as_ref(), |row, (_, words)| {
                        row.aria_description(format!("Keyboard shortcut: {words}"))
                    })
                    .aria_selected(active)
                    .relative()
                    .flex_none()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .gap(Space::M)
                    .px(Space::M)
                    .rounded(Radius::ROW)
                    .border_1()
                    .border_color(if active {
                        theme.colors.text_secondary
                    } else {
                        gpui::transparent_black()
                    })
                    .when(active, |row| row.bg(theme.colors.fill_hover))
                    .hover(|row| row.bg(theme.colors.fill_hover))
                    .cursor_pointer()
                    .child(
                        icon(entry.icon)
                            .flex_none()
                            .text_color(theme.colors.text_secondary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(body.size)
                            .child(entry.label),
                    )
                    .when_some(binding, |row, (label, _)| {
                        row.child(
                            div()
                                .flex_none()
                                .text_size(detail.size)
                                .text_color(theme.colors.text_secondary)
                                .child(label),
                        )
                    })
                    .when(active, |row| {
                        row.child(
                            div()
                                .text_size(detail.size)
                                .text_color(theme.colors.text_secondary)
                                .child("↵"),
                        )
                    })
                    .on_click(cx.listener(move |palette, _, window, cx| {
                        if palette
                            .entries(cx)
                            .iter()
                            .any(|entry| entry.action == action)
                        {
                            (palette.finish)(Some(action), window, cx)
                        }
                    }))
            })
            .collect::<Vec<_>>();
        let card = div()
            .id("quick-actions-card")
            .role(Role::Dialog)
            .aria_label("Quick Actions")
            .aria_description(
                "Type an action name or keyboard shortcut. Up and Down select, Return runs, Escape closes.",
            )
            .key_context(CONTEXT)
            .on_action(cx.listener(|palette, _: &MoveDown, _, cx| palette.step(1, cx)))
            .on_action(cx.listener(|palette, _: &MoveUp, _, cx| palette.step(-1, cx)))
            .on_action(cx.listener(|palette, _: &FocusNext, window, cx| palette.tab_step(1, window, cx)))
            .on_action(cx.listener(|palette, _: &FocusPrevious, window, cx| palette.tab_step(-1, window, cx)))
            .occlude()
            .relative()
            .w_full()
            .max_w(px(520.))
            .gap(Space::S)
            .p(Space::L)
            .rounded(Radius::POPOVER)
            .flex()
            .flex_col()
            .child(glass_surface(Glass::Card, &theme))
            .child(
                div()
                    .relative()
                    .text_size(heading.size)
                    .font_weight(heading.weight)
                    .child("Quick Actions"),
            )
            .child(div().relative().child(self.field.clone()))
            .child(
                div()
                    .id("quick-action-selection-status")
                    .role(Role::Status)
                    .a11y_synthetic_children(move |builder| {
                        write_selection_status(builder.parent_node(), &accessible_status);
                    })
                    .text_color(theme.colors.text_secondary)
                    .text_size(detail.size)
                    .line_height(detail.line_height)
                    .child(selection_status),
            )
            .child(
                div()
                    .id("quick-action-results")
                    .role(Role::List)
                    .aria_label("Available actions")
                    .relative()
                    .flex()
                    .flex_col()
                    .max_h(
                        (window.viewport_size().height
                            - px(184.)
                            - detail.line_height * 2.
                            - Space::S)
                            .max(px(72.))
                            .min(px(300.)),
                    )
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .child(
                div()
                    .relative()
                    .text_color(theme.colors.text_secondary)
                    .text_size(detail.size)
                    .child("↑ ↓   Select     ↵   Run     Esc   Close"),
            );
        deferred(
            div()
                .id("quick-actions-scrim")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .px(Space::L)
                .bg(gpui::black().opacity(0.28))
                .on_key_down(
                    cx.listener(|palette, event: &gpui::KeyDownEvent, window, cx| {
                        let key = &event.keystroke;
                        if key.key == "escape" && !key.modifiers.modified()
                            || shortcut(key, cfg!(target_os = "macos"), true, false)
                                == Some(Shortcut::QuickActions)
                        {
                            (palette.finish)(None, window, cx);
                            cx.stop_propagation();
                        }
                        // Unhandled characters must reach the platform input handler.
                        // Shell::key_pressed declines them while the palette is open.
                    }),
                )
                .child(card),
        )
        .priority(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_status_is_a_polite_atomic_accesskit_node_without_focus_or_click() {
        let mut node = accesskit::Node::new(Role::Status);
        for label in [
            "Selected: Search music",
            "Selected: Toggle Up Next",
            "This view changed. Select an action again.",
            "No available actions match.",
        ] {
            write_selection_status(&mut node, label);
            assert_eq!(node.role(), Role::Status);
            assert_eq!(node.label(), Some(label));
            assert_eq!(node.live(), Some(accesskit::Live::Polite));
            assert!(node.is_live_atomic());
            assert!(!node.supports_action(accesskit::Action::Focus));
            assert!(!node.supports_action(accesskit::Action::Click));
        }
    }

    #[test]
    fn fixed_actions_filter_by_words_not_executable_commands() {
        let matches = |query| {
            ENTRIES
                .iter()
                .filter(|entry| entry.matches(query))
                .map(|entry| entry.action)
                .collect::<Vec<_>>()
        };
        assert_eq!(matches("SLEEP 30"), [Action::Sleep(Sleep::Minutes(30))]);
        assert_eq!(matches("SHOW UP NEXT"), [Action::Key(Shortcut::UpNext)]);
        assert_eq!(matches("mini"), [Action::Key(Shortcut::MiniPlayer)]);
        assert_eq!(
            matches("album cover"),
            [Action::Focus(FullPlayerStart::Artwork)]
        );
        assert_eq!(
            matches("focus words"),
            [Action::Focus(FullPlayerStart::Lyrics)]
        );
        assert!(matches("sleep 99999999999999999").is_empty());
        assert!(matches("rm -rf").is_empty());
    }

    #[test]
    fn command_ids_are_unique_after_filtering_and_reordering() {
        let labels: std::collections::HashSet<_> =
            ENTRIES.iter().map(|entry| entry.label).collect();
        assert_eq!(labels.len(), ENTRIES.len());
    }

    #[test]
    fn timer_parts_are_mutually_exclusive() {
        assert_eq!(Sleep::from_parts(Some(30), false), Sleep::Minutes(30));
        assert_eq!(Sleep::from_parts(None, true), Sleep::End);
        assert_eq!(Sleep::from_parts(None, false), Sleep::Off);
    }
}

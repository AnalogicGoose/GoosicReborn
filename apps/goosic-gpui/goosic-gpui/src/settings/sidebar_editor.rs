//! An inline disclosure, not a modal. The Settings shortcut always reaches it, even with every
//! optional destination hidden. Actions below change only local, presentation preferences.
use super::*;
use crate::sidebar::{self, PinEdit};
use goosic_gpui_kit::motion::arrive;
use goosic_gpui_kit::tokens::TAB_RISE;
use goosic_shell_support::sidebar_pins::{Pin, PinKey, PinScope, LIMIT};
use gpui::{Bounds, ClickEvent, FocusHandle, Global, Pixels, RenderOnce};
use std::{cell::Cell, rc::Rc};

struct Visible(bool);
impl Global for Visible {}

pub(super) fn show(open: bool, cx: &mut App) {
    cx.set_global(Visible(open));
    cx.refresh_windows();
}

// A transfer is window-local and lives only until the next editor draw. The anchor is not a
// tab stop: after the new tree is painted, GPUI enters the first enabled button in that row.
#[derive(Clone)]
enum Landing {
    Pin(PinScope, PinKey),
    Done,
}

struct Transfer {
    anchor: FocusHandle,
    landing: Option<Landing>,
}

struct DestinationFrame {
    focus: FocusHandle,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl DestinationFrame {
    fn wrapper(target: Option<&Self>) -> gpui::Div {
        div().when_some(target, |d, target| {
            let measured = target.bounds.clone();
            d.track_focus(&target.focus)
                .on_children_prepainted(move |children, _, _| {
                    measured.set(children.first().copied())
                })
        })
    }
}

impl SidebarViewport {
    // GPUI focus does not scroll. Only on an explicit keyboard transfer, reveal just enough
    // of the known destination for its focus ring to clear the title bar and actual player.
    fn reveal(&self, target: Bounds<Pixels>, window: &mut Window) {
        let viewport = self.scroll.bounds();
        let mut top = viewport.top() + goosic_gpui_kit::Size::TITLE_BAR + Space::XS;
        let mut bottom = viewport.bottom() - self.player_clearance;
        if bottom - top < target.size.height {
            top = viewport.top();
            bottom = viewport.bottom();
        }
        let delta = if target.top() < top {
            top - target.top()
        } else if target.bottom() > bottom {
            bottom - target.bottom()
        } else {
            return;
        };
        let mut offset = self.scroll.offset();
        let y = (offset.y + delta).clamp(-self.scroll.max_offset().y, px(0.));
        if y != offset.y {
            offset.y = y;
            self.scroll.set_offset(offset);
            window.refresh();
        }
    }
}

#[derive(IntoElement)]
struct Editor(Entity<ShellState>, SidebarViewport);

pub(super) fn view(state: &Entity<ShellState>, viewport: SidebarViewport) -> AnyElement {
    Editor(state.clone(), viewport).into_any_element()
}

impl RenderOnce for Editor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let transfer = window.use_keyed_state("sidebar-pin-focus", cx, |_, cx| Transfer {
            anchor: cx.focus_handle(),
            landing: None,
        });
        let (anchor, landing) = transfer.update(cx, |s, _| (s.anchor.clone(), s.landing.take()));
        let opened = cx.try_global::<Visible>().is_some_and(|x| x.0);
        let redirect = opened && landing.is_some() && anchor.is_focused(window);
        let frame = redirect.then(|| DestinationFrame {
            focus: anchor.clone(),
            bounds: Rc::new(Cell::new(None)),
        });
        if let Some(frame) = &frame {
            let measured = frame.bounds.clone();
            let viewport = self.1.clone();
            window.defer(cx, move |window, cx| {
                // Never steal focus after a new click or keystroke.
                if anchor.is_focused(window) {
                    if let Some(bounds) = measured.get() {
                        viewport.reveal(bounds, window);
                    }
                    window.focus_next(cx);
                }
            });
        }
        let live = self.0.read(cx);
        let pin = match landing {
            Some(Landing::Pin(owner, key))
                if sidebar::pin_scope(live).as_ref() == Some(&owner)
                    && Preferences::get(cx)
                        .sidebar_playlist_pins
                        .contains_key(owner.profile, &key) =>
            {
                Some(key)
            }
            _ => None,
        };
        let theme = cx.global::<Theme>();
        build(
            &self.0,
            theme,
            cx,
            opened,
            &transfer,
            frame.as_ref(),
            pin.as_ref(),
        )
    }
}

fn same_order(stored: &[Pin], expected: &[PinKey]) -> bool {
    stored.iter().map(|pin| &pin.key).eq(expected)
}

fn edit(
    state: &Entity<ShellState>,
    owner: &PinScope,
    expected: &[PinKey],
    action: &PinEdit,
    landing: Option<Landing>,
    transfer: &Entity<Transfer>,
    event: &ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    // Another window can edit the local preferences before this rendered row's
    // event arrives. Never apply an old positional move or clear a changed list,
    // and never use the old neighboring focus target in a new account.
    if sidebar::pin_scope(state.read(cx)).as_ref() != Some(owner)
        || !same_order(
            Preferences::get(cx)
                .sidebar_playlist_pins
                .list(owner.profile),
            expected,
        )
    {
        cx.refresh_windows();
        return;
    }
    // A pointer or a rejected stale action never initiates a keyboard handoff.
    let landing = landing.filter(|_| matches!(event, ClickEvent::Keyboard(_)));
    sidebar::edit_pins(state, owner, action, cx);
    if let Some(target) = landing {
        if !same_order(
            Preferences::get(cx)
                .sidebar_playlist_pins
                .list(owner.profile),
            expected,
        ) {
            transfer.update(cx, |s, _| s.landing = Some(target));
            window.focus(&transfer.read(cx).anchor.clone(), cx);
        }
    }
}

fn build(
    state: &Entity<ShellState>,
    theme: &Theme,
    cx: &App,
    opened: bool,
    transfer: &Entity<Transfer>,
    frame: Option<&DestinationFrame>,
    pin: Option<&PinKey>,
) -> AnyElement {
    let head = div().flex().flex_col().child(row(
        "Sidebar",
        Some("Choose your destinations and arrange pinned music on this device."),
        DestinationFrame::wrapper(frame.filter(|_| pin.is_none()))
            .id("sidebar-editor-disclosure")
            .debug_selector(|| "sidebar-editor-disclosure".into())
            .child(
                Button::new(
                    "sidebar-edit-toggle",
                    if opened {
                        "Done editing sidebar"
                    } else {
                        "Edit sidebar"
                    },
                )
                .on_click(move |_, _, cx| show(!opened, cx)),
            ),
        theme,
    ));
    if !opened {
        return head.into_any_element();
    }
    let opens = |rows: gpui::Div| {
        head.child(arrive("sidebar-editor-opens", -TAB_RISE, rows).as_tab())
            .into_any_element()
    };
    let mut editor = div().flex().flex_col();
    let prefs = Preferences::get(cx);
    editor = editor.child(row(
        "Always available",
        Some("Search, Home and Settings stay within reach."),
        div(),
        theme,
    ));
    for entry in sidebar::GROUPS.iter().flat_map(|(_, rows)| *rows) {
        let Some(key) = entry.to.visibility_key().filter(|k| k.hideable()) else {
            continue;
        };
        editor = editor.child(row(
            entry.label,
            None,
            Switch::new(
                SharedString::from(format!("visible-{}", key.key())),
                format!("Show {} in sidebar", entry.label),
                prefs.hidden_sidebar_items.shown(key),
            )
            .bare()
            .on_change(move |shown, _, cx| {
                Preferences::change(cx, |p| p.hidden_sidebar_items.set_shown(key, shown));
                cx.refresh_windows();
            }),
            theme,
        ));
    }
    let restore_transfer = transfer.clone();
    editor = editor.child(row(
        "Default destinations",
        Some("Restore all nine shortcuts. Your pins stay as they are."),
        div()
            .debug_selector(|| "sidebar-editor-restore".into())
            .child(
                Button::new("restore-sidebar-destinations", "Restore defaults")
                    .disabled(prefs.hidden_sidebar_items == Default::default())
                    .on_click(move |event, window, cx| {
                        // A queued click on an already-disabled control does nothing.
                        if Preferences::get(cx).hidden_sidebar_items == Default::default() {
                            return;
                        }
                        Preferences::change(cx, |p| p.hidden_sidebar_items.reset());
                        // The button is about to become disabled and lose its focus handle.
                        // Reuse the editor's scoped handoff to its visible Done control.
                        if matches!(event, ClickEvent::Keyboard(_)) {
                            restore_transfer.update(cx, |s, _| s.landing = Some(Landing::Done));
                            window.focus(&restore_transfer.read(cx).anchor.clone(), cx);
                        }
                        cx.refresh_windows();
                    }),
            ),
        theme,
    ));
    let live = state.read(cx);
    let Some(owner) = sidebar::pin_scope(live) else {
        return opens(editor.child(row(
            "Pinned music",
            Some("Available after your signed-in account is confirmed."),
            div(),
            theme,
        )));
    };
    let stored = prefs.sidebar_playlist_pins.list(owner.profile);
    // Share one captured typed order among buttons, not a copy per row.
    let expected: Rc<[PinKey]> = stored
        .iter()
        .map(|pin| pin.key.clone())
        .collect::<Vec<_>>()
        .into();
    let at_limit = stored.len() == LIMIT;
    editor = editor.child(row(
        "Pinned music",
        Some(if at_limit {
            "The sidebar is full (30 pins). Unpin one to add another."
        } else {
            "On an album, artist or your own playlist, open More and choose Pin to sidebar. Only this device changes."
        }),
        div(),
        theme,
    ));
    let mut has_unavailable = false;
    // Keep the entire stored order, including temporarily missing playlists. These rows
    // are local preferences and may be moved or unpinned without looking up another account.
    for (index, saved) in stored.iter().enumerate() {
        let key = saved.key.clone();
        let kind = key.kind_label();
        let kind_lower = kind.to_ascii_lowercase();
        let element = format!("{kind_lower}-{}", key.id());
        let live_title = sidebar::pin_title(live, saved);
        let unavailable = live_title.is_none();
        has_unavailable |= unavailable;
        let title = live_title.unwrap_or_else(|| format!("Unavailable {kind_lower}"));
        let group_label = if unavailable {
            format!(
                "Unavailable pinned {kind_lower}, {} of {}",
                index + 1,
                stored.len()
            )
        } else {
            format!(
                "Pinned {kind_lower}: {title}, {} of {}",
                index + 1,
                stored.len()
            )
        };
        let top = index.checked_sub(1).map(|i| stored[i].key.clone());
        let next = stored.get(index + 1).map(|p| p.key.clone());
        let button =
            |verb: &str, label: &'static str, action: Option<PinEdit>, landing: Option<Landing>| {
                let state = state.clone();
                let transfer = transfer.clone();
                let owner = owner.clone();
                let expected = expected.clone();
                Button::new(SharedString::from(format!("pin-{verb}-{element}")), label)
                    .disabled(action.is_none())
                    .on_click(move |event, window, cx| {
                        if let Some(action) = &action {
                            edit(
                                &state,
                                &owner,
                                &expected,
                                action,
                                landing.clone(),
                                &transfer,
                                event,
                                window,
                                cx,
                            );
                        }
                    })
            };
        // The group and IDs distinguish equal song/entity names by kind and opaque
        // identity. A missing playlist never displays its old private title or ID.
        let survivor = next
            .as_ref()
            .or(top.as_ref())
            .map(|neighbor| Landing::Pin(owner.clone(), neighbor.clone()))
            .unwrap_or(Landing::Done);
        let same_row = || Landing::Pin(owner.clone(), key.clone());
        let controls = div()
            .flex()
            .flex_wrap()
            .gap(Space::XS)
            .child(button(
                "up",
                "Move up",
                top.map(|x| PinEdit::Move(key.clone(), x)),
                (index == 1).then(same_row),
            ))
            .child(button(
                "down",
                "Move down",
                next.map(|x| PinEdit::Move(key.clone(), x)),
                (index + 2 == stored.len()).then(same_row),
            ))
            .child(button(
                "off",
                "Unpin",
                Some(PinEdit::Remove(key.clone())),
                Some(survivor),
            ));
        editor = editor.child(
            DestinationFrame::wrapper(frame.filter(|_| pin == Some(&key)))
                .id(SharedString::from(format!("pin-controls-{element}")))
                .debug_selector(|| format!("sidebar-editor-pin-{element}"))
                .role(gpui::Role::Group)
                .aria_label(group_label)
                .child(row(
                    title,
                    Some(if unavailable {
                        "Not currently available. You can move or unpin this shortcut."
                    } else {
                        kind
                    }),
                    controls,
                    theme,
                )),
        );
    }
    // Keep the existing device-only Clear All path, while also allowing individual
    // unavailable pins to be removed without destroying the whole list.
    if has_unavailable {
        let state = state.clone();
        let transfer = transfer.clone();
        let clear = Button::new("sidebar-clear-all-pins", "Clear all pins").on_click(
            move |event, window, cx| {
                edit(
                    &state,
                    &owner,
                    &expected,
                    &PinEdit::Clear,
                    Some(Landing::Done),
                    &transfer,
                    event,
                    window,
                    cx,
                );
            },
        );
        editor = editor.child(row(
            "Unavailable pins",
            Some("Clear all pins to remove every shortcut from this device, including unavailable items."),
            clear,
            theme,
        ));
    }
    opens(editor)
}

#[cfg(test)]
#[path = "sidebar_editor_tests.rs"]
mod tests;

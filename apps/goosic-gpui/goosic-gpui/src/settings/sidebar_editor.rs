//! An inline disclosure, not a modal. The Settings shortcut always reaches it, even with every
//! optional destination hidden. Actions below change only local, presentation preferences.
use super::*;
use crate::sidebar::{self, PinEdit};
use goosic_shell_support::sidebar_pins::playlist_key;
use gpui::{Bounds, ClickEvent, FocusHandle, Global, Pixels, RenderOnce};
use std::{cell::Cell, rc::Rc};
use uuid::Uuid;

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
    Pin(Uuid, String),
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
            Some(Landing::Pin(owner, id))
                if sidebar::pin_scope(live) == Some(owner)
                    && Preferences::get(cx)
                        .sidebar_playlist_pins
                        .contains(owner, &id)
                    && live.owns_playlist(&id) =>
            {
                Some(id)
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
            pin.as_deref(),
        )
    }
}

fn edit(
    state: &Entity<ShellState>,
    owner: Uuid,
    action: &PinEdit,
    landing: Option<Landing>,
    transfer: &Entity<Transfer>,
    event: &ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    // A pointer or a rejected stale action never initiates a keyboard handoff.
    let landing = landing.filter(|_| matches!(event, ClickEvent::Keyboard(_)));
    let before = landing.as_ref().map(|_| {
        Preferences::get(cx)
            .sidebar_playlist_pins
            .list(owner)
            .to_vec()
    });
    sidebar::edit_pins(state, owner, action, cx);
    if let (Some(target), Some(before)) = (landing, before) {
        if before != Preferences::get(cx).sidebar_playlist_pins.list(owner) {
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
    pin: Option<&str>,
) -> AnyElement {
    let mut editor = div().flex().flex_col().child(row(
        "Sidebar",
        Some("Choose your destinations and arrange pinned playlists on this device."),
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
        return editor.into_any_element();
    }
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
    editor = editor.child(row(
        "Default destinations",
        Some("Restore all nine shortcuts. Your pins stay as they are."),
        Button::new("restore-sidebar-destinations", "Restore defaults")
            .disabled(prefs.hidden_sidebar_items == Default::default())
            .on_click(|_, _, cx| {
                Preferences::change(cx, |p| p.hidden_sidebar_items.reset());
                cx.refresh_windows();
            }),
        theme,
    ));
    let live = state.read(cx);
    let Some(owner) = sidebar::pin_scope(live) else {
        return editor
            .child(row(
                "Pinned playlists",
                Some("Available after your signed-in library has loaded."),
                div(),
                theme,
            ))
            .into_any_element();
    };
    let stored = prefs.sidebar_playlist_pins.list(owner);
    let current: Vec<_> = stored
        .iter()
        .filter_map(|id| {
            live.library
                .playlists
                .iter()
                .find(|p| playlist_key(&p.id) == Some(id.as_str()))
        })
        .collect();
    editor = editor.child(row(
        "Pinned playlists",
        Some(
            "On a playlist you own, open More and choose Pin to sidebar. Only this device changes.",
        ),
        div(),
        theme,
    ));
    for (index, playlist) in current.iter().enumerate() {
        let id = playlist.id.clone();
        let top = index.checked_sub(1).map(|i| current[i].id.clone());
        let next = current.get(index + 1).map(|p| p.id.clone());
        let button =
            |key: &str, label: &'static str, action: Option<PinEdit>, landing: Option<Landing>| {
                let state = state.clone();
                let transfer = transfer.clone();
                Button::new(SharedString::from(format!("pin-{key}-{id}")), label)
                    .disabled(action.is_none())
                    .on_click(move |event, window, cx| {
                        if let Some(action) = &action {
                            edit(
                                &state,
                                owner,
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
        // Wrap on narrow windows rather than shrinking targets. Visible names are taken from
        // this profile's current library; never cache them for another account.
        let survivor = next
            .as_ref()
            .or(top.as_ref())
            .map(|neighbor| Landing::Pin(owner, neighbor.clone()))
            .unwrap_or(Landing::Done);
        let same_row = || Landing::Pin(owner, id.clone());
        let controls = div()
            .flex()
            .flex_wrap()
            .gap(Space::XS)
            .child(button(
                "up",
                "Move up",
                top.map(|x| PinEdit::Move(id.clone(), x)),
                (index == 1).then(same_row),
            ))
            .child(button(
                "down",
                "Move down",
                next.map(|x| PinEdit::Move(id.clone(), x)),
                (index + 2 == current.len()).then(same_row),
            ))
            .child(button(
                "off",
                "Unpin",
                Some(PinEdit::Set(id.clone(), false)),
                Some(survivor),
            ));
        editor = editor.child(
            DestinationFrame::wrapper(frame.filter(|_| pin == Some(id.as_str())))
                .id(SharedString::from(format!("pin-controls-{id}")))
                .debug_selector(|| format!("sidebar-editor-pin-{id}"))
                .role(gpui::Role::Group)
                .aria_label(format!(
                    "Pinned playlist: {}, {} of {}",
                    playlist.title,
                    index + 1,
                    current.len()
                ))
                .child(row(playlist.title.clone(), None, controls, theme)),
        );
    }
    // Not every playlist that used to exist will still be returned by the account. Do not
    // silently remove missing items after a transient or clamped catalog response.
    if stored.len() > current.len() {
        let state = state.clone();
        let transfer = transfer.clone();
        let clear = Button::new("sidebar-clear-all-pins", "Clear all pins").on_click(
            move |event, window, cx| {
                edit(
                    &state,
                    owner,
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
            Some("Some saved playlists are not in this library. Clear all pins to remove these shortcuts as well."),
            clear,
            theme,
        ));
    }
    editor.into_any_element()
}

#[cfg(test)]
#[path = "sidebar_editor_tests.rs"]
mod tests;

//! An inline disclosure, not a modal. The Settings shortcut always reaches it, even with every
//! optional destination hidden. Actions below change only local, presentation preferences.
use super::*;
use crate::sidebar::{self, PinEdit};
use goosic_shell_support::sidebar_pins::playlist_key;
use gpui::Global;

struct Visible(bool);
impl Global for Visible {}

pub(super) fn show(open: bool, cx: &mut App) {
    cx.set_global(Visible(open));
    cx.refresh_windows();
}

pub(super) fn view(state: &Entity<ShellState>, theme: &Theme, cx: &App) -> AnyElement {
    let opened = cx.try_global::<Visible>().is_some_and(|x| x.0);
    let mut editor = div().flex().flex_col().child(row(
        "Sidebar",
        Some("Choose your destinations and arrange pinned playlists on this device."),
        Button::new(
            "sidebar-edit-toggle",
            if opened {
                "Done editing sidebar"
            } else {
                "Edit sidebar"
            },
        )
        .on_click(move |_, _, cx| show(!opened, cx)),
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
        let edit = |key: &str, label: &'static str, action: Option<PinEdit>| {
            let state = state.clone();
            Button::new(SharedString::from(format!("pin-{key}-{id}")), label)
                .disabled(action.is_none())
                .on_click(move |_, _, cx| {
                    if let Some(action) = &action {
                        sidebar::edit_pins(&state, owner, action, cx);
                    }
                })
        };
        // Wrap on narrow windows rather than shrinking targets. Visible names are taken from
        // this profile's current library; never cache them for another account.
        let controls = div()
            .flex()
            .flex_wrap()
            .gap(Space::XS)
            .child(edit(
                "up",
                "Move up",
                top.map(|x| PinEdit::Move(id.clone(), x)),
            ))
            .child(edit(
                "down",
                "Move down",
                next.map(|x| PinEdit::Move(id.clone(), x)),
            ))
            .child(edit("off", "Unpin", Some(PinEdit::Set(id.clone(), false))));
        editor = editor.child(
            div()
                .id(SharedString::from(format!("pin-controls-{id}")))
                .role(gpui::Role::Group)
                .aria_label(format!("Pinned playlist: {}", playlist.title))
                .child(row(playlist.title.clone(), None, controls, theme)),
        );
    }
    // Not every playlist that used to exist will still be returned by the account. Do not
    // silently remove missing items after a transient or clamped catalog response.
    if stored.len() > current.len() {
        let state = state.clone();
        editor=editor.child(row("Unavailable pins",Some("Some saved playlists are not in this library. Clear all pins to remove these shortcuts as well."),
            Button::new("sidebar-clear-all-pins","Clear all pins").on_click(move|_,_,cx|sidebar::edit_pins(&state,owner,&PinEdit::Clear,cx)),theme));
    }
    editor.into_any_element()
}

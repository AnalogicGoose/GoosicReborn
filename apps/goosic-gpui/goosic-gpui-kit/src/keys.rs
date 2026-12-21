//! Keyboard navigation every window shares: Tab and Shift-Tab move focus through the tab stops
//! the components register, as on Windows and Linux desktops.
//!
//! GPUI binds no Tab by itself. Call [`init`] once at start-up and wrap each window's root in
//! [`focus_navigation`].

use gpui::{actions, App, InteractiveElement, KeyBinding};

actions!(goosic_kit, [FocusNext, FocusPrevious]);

/// Binds the kit's keys: focus movement and the text field's editing keys.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrevious, None),
    ]);
    crate::text_field::bind_keys(cx);
}

/// Makes Tab and Shift-Tab move focus inside `root`, a window's top element.
pub fn focus_navigation<E: InteractiveElement>(root: E) -> E {
    root.on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
        .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
}

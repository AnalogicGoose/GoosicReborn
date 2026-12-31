//! Keyboard navigation every window shares: Tab and Shift-Tab move focus through the tab stops
//! the components register, as on Windows and Linux desktops.
//!
//! GPUI binds no Tab by itself. Call [`init`] once at start-up and wrap each window's root in
//! [`focus_navigation`]. Tab visits elements in the order they are painted; [`focus_region`] puts
//! the parts of a window in reading order when what floats over the page is painted last.

use gpui::{actions, App, ClickEvent, InteractiveElement, KeyBinding, KeyboardButton, Window};

actions!(goosic_kit, [FocusNext, FocusPrevious]);

/// Binds the kit's keys: focus movement and the text field's editing keys.
pub fn init(cx: &mut App) {
    // Asked at each layout, so the system's setting and the app's own both hold at once.
    cx.stretch_scrolling_when(|cx| {
        !cx.try_global::<crate::Theme>()
            .is_some_and(|theme| theme.reduce_motion)
    });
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

/// Makes `part` one region of its window for Tab: every stop inside it comes before those of a
/// region with a higher `order`, however the regions are painted. The region is not a stop itself.
pub fn focus_region<E: InteractiveElement>(part: E, order: isize) -> E {
    part.tab_index(order).tab_stop(false).tab_group()
}

/// The key context of a song's row.
pub(crate) const SONG: &str = "GoosicSong";

/// Whether the keyboard is on a song's row. Return plays the song; Space there is the window's,
/// which pauses or plays the music with it as it does with nothing in focus. A click leaves the
/// keyboard on the row, so a row that took Space would start the song just chosen again.
pub fn song_has_focus(window: &Window) -> bool {
    window
        .context_stack()
        .last()
        .is_some_and(|context| context.contains(SONG))
}

/// GPUI turns Space into a press as it does Return; to a song's row it is not one.
pub(crate) fn is_space(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Keyboard(key) if key.button == KeyboardButton::Space)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{
        div, prelude::*, px, Context, FocusHandle, KeyUpEvent, Keystroke, TestAppContext,
        VisualTestContext, Window,
    };

    use super::*;
    use crate::{Button, Theme};

    type Pressed = Rc<RefCell<Vec<&'static str>>>;

    /// A window whose sidebar floats over the page, so it is painted after it.
    struct Floating {
        focus: FocusHandle,
        pressed: Pressed,
    }

    impl Render for Floating {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let button = |name: &'static str| {
                let pressed = self.pressed.clone();
                Button::new(name, name).on_click(move |_, _, _| pressed.borrow_mut().push(name))
            };
            focus_navigation(div().id("root").track_focus(&self.focus))
                .size_full()
                .child(focus_region(div().id("page"), 1).child(button("page")))
                .child(focus_region(div().id("player"), 2).child(button("player")))
                .child(
                    focus_region(div().id("sidebar"), 0)
                        .w(px(200.))
                        .child(button("menu"))
                        .child(button("home")),
                )
        }
    }

    /// Presses and releases Enter: a control acts when the key comes up.
    fn press(cx: &mut VisualTestContext) {
        let keystroke = Keystroke::parse("enter").expect("a key");
        cx.simulate_keystrokes("enter");
        cx.simulate_event(KeyUpEvent { keystroke });
    }

    #[gpui::test]
    fn tab_reads_the_sidebar_then_the_page_then_the_player(cx: &mut TestAppContext) {
        let pressed = Pressed::default();
        let (_, cx) = cx.add_window_view({
            let pressed = pressed.clone();
            move |window, cx| {
                init(cx);
                cx.set_global(Theme::new(true));
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                Floating { focus, pressed }
            }
        });
        for _ in 0..4 {
            cx.simulate_keystrokes("tab");
            press(cx);
        }
        assert_eq!(*pressed.borrow(), ["menu", "home", "page", "player"]);
        // Around to the start, and back again.
        cx.simulate_keystrokes("tab");
        press(cx);
        cx.simulate_keystrokes("shift-tab");
        press(cx);
        assert_eq!(pressed.borrow()[4..], ["menu", "player"]);
    }
}

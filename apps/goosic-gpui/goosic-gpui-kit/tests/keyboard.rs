//! What the keys do to the kit's rows and to what floats over a window, through GPUI's own input.

use std::cell::Cell;
use std::rc::Rc;

use goosic_gpui_kit::{Artwork, Button, Lead, ListRow, Menu, MenuItem, Popover, Theme, TrackRow};
use gpui::{
    div, prelude::*, Context, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, Window,
};

type Count = Rc<Cell<u32>>;

fn press(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_keystrokes(key);
    let keystroke = Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyUpEvent { keystroke });
}

fn ready(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::new(true));
        goosic_gpui_kit::init(cx);
    });
}

/// A song on a page, a song in a list, a list's other row and a button, in Tab's order.
struct Rows([Count; 4]);

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let [song, pick, entry, button] = self.0.clone().map(|count| {
            move |_: &gpui::ClickEvent, _: &mut Window, _: &mut gpui::App| {
                count.set(count.get() + 1)
            }
        });
        div()
            .size_full()
            .child(TrackRow::new(
                "song",
                "Song",
                Lead::Cover(Artwork::Empty),
                song,
            ))
            .child(ListRow::new("pick", "Pick").song().on_click(pick))
            .child(ListRow::new("entry", "Entry").on_click(entry))
            .child(Button::new("button", "Button").on_click(button))
    }
}

#[gpui::test]
fn enter_presses_every_row_and_space_all_but_a_songs(cx: &mut TestAppContext) {
    ready(cx);
    let counts: [Count; 4] = Default::default();
    let (_, cx) = cx.add_window_view(|_, _| Rows(counts.clone()));
    for (place, by_space) in [0, 0, 1, 1].into_iter().enumerate() {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        press(cx, "space");
        assert_eq!(counts[place].get(), by_space, "space, {place}");
        press(cx, "enter");
        assert_eq!(counts[place].get(), by_space + 1, "enter, {place}");
    }
}

/// A window that counts the keys that reach it from what floats over it.
struct Under {
    popover: bool,
    heard: Count,
    chosen: Count,
    dismissed: Count,
}

impl Render for Under {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (heard, chosen) = (self.heard.clone(), self.chosen.clone());
        let dismissed = self.dismissed.clone();
        let dismiss = move |_: &mut Window, _: &mut gpui::App| dismissed.set(dismissed.get() + 1);
        div()
            .size_full()
            .on_key_down(move |_, _, _| heard.set(heard.get() + 1))
            .child(if self.popover {
                Popover::new("popover", "Popover")
                    .on_dismiss(dismiss)
                    .into_any_element()
            } else {
                Menu::new("menu", "Menu")
                    .item(
                        MenuItem::new("item", "Item")
                            .on_click(move |_, _| chosen.set(chosen.get() + 1)),
                    )
                    .on_dismiss(dismiss)
                    .into_any_element()
            })
    }
}

#[gpui::test]
fn what_a_menu_or_a_popover_answers_goes_no_further(cx: &mut TestAppContext) {
    ready(cx);
    for popover in [false, true] {
        let counts: [Count; 3] = Default::default();
        let [heard, chosen, dismissed] = counts.clone();
        let (_, cx) = cx.add_window_view(|_, _| Under {
            popover,
            heard,
            chosen,
            dismissed,
        });
        cx.run_until_parked();
        let counted = || counts.clone().map(|count| count.get());
        if !popover {
            cx.simulate_keystrokes("down up enter");
            assert_eq!(counted(), [0, 1, 1]);
            counts[2].set(0);
        }
        cx.simulate_keystrokes("escape");
        assert_eq!(counted()[0], 0, "popover: {popover}");
        assert_eq!(counted()[2], 1);
        // What it has no use for is still the window's.
        cx.simulate_keystrokes("f11");
        assert_eq!(counted()[0], 1);
    }
}

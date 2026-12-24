//! What the keys do to the kit's rows and to what floats over a window, through GPUI's own input.

use std::cell::Cell;
use std::rc::Rc;

use goosic_gpui_kit::{Artwork, Button, Lead, ListRow, Theme, TrackRow};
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

/// A song on a page, a song in a list and a button, in Tab's order.
struct Rows([Count; 3]);

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let [song, entry, button] = self.0.clone().map(|count| {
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
            .child(ListRow::new("entry", "Entry").on_click(entry))
            .child(Button::new("button", "Button").on_click(button))
    }
}

#[gpui::test]
fn enter_plays_a_row_and_space_only_presses_buttons(cx: &mut TestAppContext) {
    ready(cx);
    let counts: [Count; 3] = Default::default();
    let (_, cx) = cx.add_window_view(|_, _| Rows(counts.clone()));
    for (place, by_space) in [0, 0, 1].into_iter().enumerate() {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        press(cx, "space");
        assert_eq!(counts[place].get(), by_space, "space, {place}");
        press(cx, "enter");
        assert_eq!(counts[place].get(), by_space + 1, "enter, {place}");
    }
}

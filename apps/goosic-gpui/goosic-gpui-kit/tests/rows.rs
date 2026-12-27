//! Where a song's title stands when there is, and is not, a line under it.

use goosic_gpui_kit::{Lead, Theme, TrackRow};
use gpui::{div, prelude::*, px, Context, TestAppContext, Window};

struct Page {
    detail: &'static str,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(600.)).child(
            TrackRow::new("row", "Snooze", Lead::Number(8), |_, _, _| {}).detail(self.detail),
        )
    }
}

/// The row's height, and how far the title's middle is below the row's.
fn measure(detail: &'static str, cx: &mut TestAppContext) -> (f32, f32) {
    cx.update(|cx| {
        cx.set_global(Theme::new(true));
        goosic_gpui_kit::init(cx);
    });
    let (_, cx) = cx.add_window_view(|_, _| Page { detail });
    cx.run_until_parked();
    let row = cx.debug_bounds("track-row").unwrap();
    let title = cx.debug_bounds("track-title").unwrap();
    (
        row.size.height.into(),
        (title.center().y - row.center().y).into(),
    )
}

#[gpui::test]
fn a_title_with_nothing_under_it_stands_in_the_middle(cx: &mut TestAppContext) {
    let (_, off) = measure("", cx);
    assert!(off.abs() < 0.5, "the title is {off} from the middle");
}

#[gpui::test]
fn a_row_is_the_same_height_with_and_without_a_second_line(cx: &mut TestAppContext) {
    let (bare, _) = measure("", cx);
    let (full, _) = measure("SZA", cx);
    assert_eq!(bare, full);
}

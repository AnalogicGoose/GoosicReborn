//! What a wheel, a trackpad and a finger do to the kit's controls, through GPUI's own input.

use std::cell::Cell;
use std::rc::Rc;

use goosic_gpui_kit::{Button, ScrollView, Shelf, Slider, Theme};
use gpui::{
    div, point, prelude::*, px, Context, InputEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, ScrollHandle, TestAppContext,
    TouchEvent, TouchId, TouchPhase, VisualTestContext, Window,
};

#[derive(Default)]
struct Heard {
    presses: Cell<u32>,
    value: Cell<f32>,
}

struct Page {
    scroll: ScrollHandle,
    heard: Rc<Heard>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (pressed, moved) = (self.heard.clone(), self.heard.clone());
        let cards = (0..20).map(|card| {
            div()
                .w(px(150.))
                .h(px(150.))
                .flex_none()
                .when(card == 0, |first| first.debug_selector(|| "card".into()))
        });
        div().size_full().child(
            ScrollView::new("page", "Page")
                .track(self.scroll.clone())
                .child(div().debug_selector(|| "press".into()).child(
                    Button::new("press", "Press").on_click(move |_, _, _| {
                        pressed.presses.set(pressed.presses.get() + 1);
                    }),
                ))
                .child(
                    div().debug_selector(|| "slide".into()).w(px(200.)).child(
                        Slider::new("slide", "Slide", 0.5)
                            .on_change(move |value, _, _| moved.value.set(value)),
                    ),
                )
                .child(Shelf::new("shelf", "Shelf").items(cards))
                .child(div().h(px(3000.))),
        )
    }
}

fn open(cx: &mut TestAppContext) -> (ScrollHandle, Rc<Heard>, &mut VisualTestContext) {
    cx.update(|cx| {
        let mut theme = Theme::new(true);
        theme.reduce_motion = true;
        cx.set_global(theme);
        goosic_gpui_kit::init(cx);
    });
    let (scroll, heard) = (ScrollHandle::new(), Rc::new(Heard::default()));
    let page = Page {
        scroll: scroll.clone(),
        heard: heard.clone(),
    };
    let (_, cx) = cx.add_window_view(|_, _| page);
    cx.run_until_parked();
    (scroll, heard, cx)
}

fn middle(cx: &mut VisualTestContext, name: &'static str) -> Point<Pixels> {
    cx.debug_bounds(name).unwrap().center()
}

fn wheel(cx: &mut VisualTestContext, at: Point<Pixels>, x: f32, y: f32) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    for _ in 0..5 {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
    }
    cx.run_until_parked();
}

fn finger(cx: &mut VisualTestContext, id: u64, path: &[Point<Pixels>]) {
    for (step, position) in path.iter().enumerate() {
        let phase = match step {
            0 => TouchPhase::Started,
            last if last + 1 == path.len() => TouchPhase::Ended,
            _ => TouchPhase::Moved,
        };
        cx.simulate_event(TouchEvent {
            id: TouchId(id),
            phase,
            position: *position,
            ..Default::default()
        });
        cx.run_until_parked();
    }
}

#[gpui::test]
fn scrolling_down_leaves_a_shelf_where_it_is(cx: &mut TestAppContext) {
    let (scroll, _, cx) = open(cx);
    let at = middle(cx, "card");
    wheel(cx, at, 0., -20.);
    assert!(scroll.offset().y < px(0.), "the page scrolls");
    assert_eq!(middle(cx, "card").x, at.x, "the shelf slid sideways");
}

#[gpui::test]
fn scrolling_sideways_moves_only_the_shelf(cx: &mut TestAppContext) {
    let (scroll, _, cx) = open(cx);
    let at = middle(cx, "card");
    wheel(cx, at, -20., 0.);
    assert!(middle(cx, "card").x < at.x, "the shelf scrolls");
    assert_eq!(scroll.offset().y, px(0.), "the page moved");
}

#[gpui::test]
fn a_tap_presses_once(cx: &mut TestAppContext) {
    let (_, heard, cx) = open(cx);
    let at = middle(cx, "press");
    finger(cx, 1, &[at, at]);
    assert_eq!(heard.presses.get(), 1);
}

#[gpui::test]
fn a_finger_scrolls_the_page_and_presses_nothing(cx: &mut TestAppContext) {
    let (scroll, heard, cx) = open(cx);
    let at = middle(cx, "press") + point(px(0.), px(200.));
    let path: Vec<_> = (0..8)
        .map(|step| at - point(px(0.), px(20. * step as f32)))
        .collect();
    finger(cx, 1, &path);
    assert!(scroll.offset().y < px(-50.), "{:?}", scroll.offset());
    assert_eq!(heard.presses.get(), 0);
}

#[gpui::test]
fn a_finger_drags_a_slider_without_scrolling(cx: &mut TestAppContext) {
    let (scroll, heard, cx) = open(cx);
    let at = middle(cx, "slide");
    let path: Vec<_> = (0..6)
        .map(|step| at + point(px(10. * step as f32), px(0.)))
        .collect();
    finger(cx, 1, &path);
    assert!(
        (heard.value.get() - 0.75).abs() < 0.03,
        "{}",
        heard.value.get()
    );
    assert_eq!(scroll.offset().y, px(0.));
}

#[gpui::test]
fn a_tap_let_go_before_the_next_frame_does_not_hold_a_slider(cx: &mut TestAppContext) {
    let (_, heard, cx) = open(cx);
    let at = middle(cx, "slide");
    cx.update(|window, cx| {
        let down = MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        let up = MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(down.to_platform_input(), cx);
        window.dispatch_event(up.to_platform_input(), cx);
    });
    cx.run_until_parked();
    cx.simulate_mouse_move(at + point(px(60.), px(0.)), None, Modifiers::default());
    assert!(
        (heard.value.get() - 0.5).abs() < 0.03,
        "{}",
        heard.value.get()
    );
}

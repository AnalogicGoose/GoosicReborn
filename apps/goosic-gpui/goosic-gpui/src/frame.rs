//! The window's frame. There is no title bar to see: the page and the sidebar run up to the top
//! edge, and a band along it moves the window, as on the Mac. The Mac keeps its own three buttons;
//! Windows and a Linux desktop that leaves the frame to us get theirs from here.

use goosic_gpui_kit::{icon, tooltip, Icon, Size, Theme};
use gpui::{
    div, prelude::*, px, AnyElement, App, CursorStyle, Decorations, Div, ElementId, MouseButton,
    ResizeEdge, Role, Stateful, Window, WindowControlArea,
};

/// How close to an edge the pointer resizes the window, where the frame is ours.
const EDGE: gpui::Pixels = px(5.);

/// The band that moves the window: drag it, or double-click it for what the system does with a
/// title bar. It takes the clicks meant for whatever has scrolled beneath it.
pub fn drag_band(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let id = id.into();
    let pressed = window.use_keyed_state((id.clone(), "pressed"), cx, |_, _| false);
    let (down, up, moved) = (pressed.clone(), pressed.clone(), pressed);
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(Size::TITLE_BAR)
        .block_mouse_except_scroll()
        // Windows moves and maximises the window itself wherever this area is.
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            down.update(cx, |pressed, _| *pressed = true)
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            up.update(cx, |pressed, _| *pressed = false)
        })
        // Started by the first movement, not by the press, so a double click is still one.
        .on_mouse_move(move |event, window, cx| {
            if *moved.read(cx) {
                moved.update(cx, |pressed, _| *pressed = false);
                if event.dragging() {
                    window.start_window_move();
                }
            }
        })
        .on_click(|event, window, _| {
            if event.click_count() == 2 {
                if cfg!(target_os = "macos") {
                    window.titlebar_double_click();
                } else if !cfg!(target_os = "windows") {
                    window.zoom_window();
                }
            }
        })
}

/// A control drawn over a band. Nothing else stops the band from taking the press too: Windows,
/// which asks only whether the pointer is over the band, would move the window instead of
/// clicking, and on every system a double click would also zoom the window and a press dragged
/// off the control would move it.
pub fn over_band(control: impl IntoElement) -> Div {
    div().flex().flex_none().occlude().child(control)
}

/// Whether nobody else draws Minimise, Maximise and Close.
fn draws_caption(window: &Window) -> bool {
    cfg!(target_os = "windows")
        || matches!(window.window_decorations(), Decorations::Client { .. })
        // Development only: to look at the buttons on the Mac.
        || std::env::var_os("GOOSIC_CAPTION").is_some()
}

/// The room those three take, for what else is at the top trailing corner.
pub fn caption_width(window: &Window) -> gpui::Pixels {
    if draws_caption(window) {
        Size::CAPTION_WIDTH * 3.
    } else {
        px(0.)
    }
}

/// Minimise, Maximise or Restore, and Close, at the top trailing corner.
pub fn caption(window: &Window, theme: &Theme) -> Option<AnyElement> {
    if !draws_caption(window) {
        return None;
    }
    let can = window.window_controls();
    let button = |name: &'static str, glyph: Icon, area: WindowControlArea| {
        let close = area == WindowControlArea::Close;
        let hover = if close {
            gpui::rgb(0xC42B1C).into()
        } else {
            theme.colors.fill_strong
        };
        div()
            .id(name)
            .role(Role::Button)
            .aria_label(name)
            .tooltip(tooltip(name))
            .window_control_area(area)
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .w(Size::CAPTION_WIDTH)
            .h(Size::CAPTION_HEIGHT)
            .hover(move |style| style.bg(hover))
            .child(
                icon(glyph)
                    .size(px(18.))
                    .text_color(theme.colors.text_primary),
            )
            // Windows acts on the area itself, and would then act twice.
            .when(!cfg!(target_os = "windows"), |button| {
                button.on_click(move |_, window, _| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    WindowControlArea::Close => window.remove_window(),
                    WindowControlArea::Drag => {}
                })
            })
    };
    let (zoom, glyph) = if window.is_maximized() {
        ("Restore", Icon::WindowRestore)
    } else {
        ("Maximize", Icon::WindowMaximize)
    };
    Some(
        div()
            .id("caption")
            .absolute()
            .top_0()
            .right_0()
            .flex()
            .when(can.minimize, |row| {
                row.child(button(
                    "Minimize",
                    Icon::WindowMinimize,
                    WindowControlArea::Min,
                ))
            })
            .when(can.maximize, |row| {
                row.child(button(zoom, glyph, WindowControlArea::Max))
            })
            .child(button("Close", Icon::Close, WindowControlArea::Close))
            .into_any_element(),
    )
}

/// The edges to resize by and a hairline round the window, where a Linux desktop leaves both to
/// the application. Everywhere else the system has them.
pub fn edges(window: &Window, theme: &Theme) -> Vec<AnyElement> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Vec::new();
    };
    if window.is_maximized() || window.is_fullscreen() {
        return Vec::new();
    }
    let strip = |edge: ResizeEdge, cursor: CursorStyle| {
        div()
            .absolute()
            .occlude()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                window.start_window_resize(edge)
            })
    };
    let corner = EDGE * 2.;
    let mut parts = vec![div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .border_1()
        .border_color(theme.colors.hairline)
        .into_any_element()];
    let sides = [
        (
            !tiling.top,
            strip(ResizeEdge::Top, CursorStyle::ResizeUpDown)
                .top_0()
                .left_0()
                .w_full()
                .h(EDGE),
        ),
        (
            !tiling.bottom,
            strip(ResizeEdge::Bottom, CursorStyle::ResizeUpDown)
                .bottom_0()
                .left_0()
                .w_full()
                .h(EDGE),
        ),
        (
            !tiling.left,
            strip(ResizeEdge::Left, CursorStyle::ResizeLeftRight)
                .top_0()
                .left_0()
                .h_full()
                .w(EDGE),
        ),
        (
            !tiling.right,
            strip(ResizeEdge::Right, CursorStyle::ResizeLeftRight)
                .top_0()
                .right_0()
                .h_full()
                .w(EDGE),
        ),
        // Over the sides, so a corner resizes both ways.
        (
            !(tiling.top || tiling.left),
            strip(ResizeEdge::TopLeft, CursorStyle::ResizeUpLeftDownRight)
                .top_0()
                .left_0()
                .size(corner),
        ),
        (
            !(tiling.top || tiling.right),
            strip(ResizeEdge::TopRight, CursorStyle::ResizeUpRightDownLeft)
                .top_0()
                .right_0()
                .size(corner),
        ),
        (
            !(tiling.bottom || tiling.left),
            strip(ResizeEdge::BottomLeft, CursorStyle::ResizeUpRightDownLeft)
                .bottom_0()
                .left_0()
                .size(corner),
        ),
        (
            !(tiling.bottom || tiling.right),
            strip(ResizeEdge::BottomRight, CursorStyle::ResizeUpLeftDownRight)
                .bottom_0()
                .right_0()
                .size(corner),
        ),
    ];
    parts.extend(
        sides
            .into_iter()
            .filter(|(free, _)| *free)
            .map(|(_, strip)| strip.into_any_element()),
    );
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{Context, Modifiers, TestAppContext};

    /// A band with one control on it, as Back is on the title band.
    struct Top {
        over: bool,
        band: Rc<Cell<u32>>,
        control: Rc<Cell<u32>>,
    }

    impl Render for Top {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (band, pressed) = (self.band.clone(), self.control.clone());
            let control = div()
                .id("control")
                .debug_selector(|| "control".into())
                .w(px(40.))
                .h(px(30.))
                .on_click(move |_, _, _| pressed.set(pressed.get() + 1));
            let control = if self.over {
                over_band(control).into_any_element()
            } else {
                control.into_any_element()
            };
            div().size_full().relative().child(
                drag_band("band", window, cx)
                    .on_mouse_down(MouseButton::Left, move |_, _, _| band.set(band.get() + 1))
                    .child(div().absolute().top(px(10.)).left(px(10.)).child(control)),
            )
        }
    }

    /// Returns how often the band and the control each heard one click on the control.
    fn click(over: bool, cx: &mut TestAppContext) -> (u32, u32) {
        let (band, control) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let top = Top {
            over,
            band: band.clone(),
            control: control.clone(),
        };
        let (_, cx) = cx.add_window_view(|_, _| top);
        cx.run_until_parked();
        let at = cx.debug_bounds("control").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        (band.get(), control.get())
    }

    /// The band hears every press over it unless the control stands in its way, and that same
    /// press is what Windows takes for the title bar's.
    #[gpui::test]
    fn a_control_over_the_band_keeps_its_press(cx: &mut TestAppContext) {
        assert_eq!(click(false, cx), (1, 1), "the band hears it too");
        assert_eq!(click(true, cx), (0, 1));
    }
}

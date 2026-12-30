//! The window's frame. There is no title bar to see: the page and the sidebar run up to the top
//! edge, and a band along it moves the window, as on the Mac. The Mac keeps its own three buttons;
//! Windows and a Linux desktop that leaves the frame to us get theirs from here.

use goosic_gpui_kit::{icon, system, tooltip, Icon, Size, Theme};
use gpui::{
    div, prelude::*, px, AnyElement, App, CursorStyle, Decorations, Div, ElementId, MouseButton,
    ResizeEdge, Role, Stateful, Window, WindowControlArea,
};

/// How close to an edge the pointer resizes the window, where the frame is ours.
const EDGE: gpui::Pixels = px(5.);

/// Where the Mac's three buttons are in the main window.
pub const WINDOW_BUTTONS: gpui::Point<gpui::Pixels> = gpui::point(px(19.), px(19.));

/// The band that moves the window: drag it, or double-click it for what the system does with a
/// title bar. It takes the clicks meant for whatever has scrolled beneath it.
pub fn drag_band(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    drags(id, window, cx)
        // A Linux desktop that leaves the frame to us still offers its window menu there, as
        // Windows does over its own caption area.
        .on_mouse_down(MouseButton::Right, |event, window, cx| {
            if offers_window_menu(
                cfg!(any(target_os = "linux", target_os = "freebsd")),
                window.window_decorations(),
            ) {
                window.show_window_menu(event.position);
                cx.stop_propagation();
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

/// Whether a right press on the band is ours to answer with the desktop's window menu: on Linux,
/// where the window has no title bar of the system's. Windows shows its own menu over the caption
/// area, and a Mac title bar has none.
fn offers_window_menu(linux: bool, decorations: Decorations) -> bool {
    linux && matches!(decorations, Decorations::Client { .. })
}

/// The same with nothing for a double click, for a place that does not look like a title bar.
pub fn drags(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Stateful<Div> {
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
}

/// A control standing on a [`drag_band`]. Windows takes every press on the band for its title bar,
/// so whatever is to be clicked there has to hide the band from the pointer.
pub fn on_band(control: impl IntoElement) -> Div {
    div().occlude().child(control)
}

/// Whether nobody else draws Minimise, Maximise and Close.
fn draws_caption(window: &Window) -> bool {
    cfg!(target_os = "windows")
        || matches!(window.window_decorations(), Decorations::Client { .. })
        || system::previews_windows()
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
    let button = |name, glyph, area| caption_button(name, glyph, area, close_main, theme);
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

/// Minimise and Close alone, for a window too small to have use for Maximise, whose corners are
/// `corner` round.
pub fn small_caption(window: &Window, theme: &Theme, corner: gpui::Pixels) -> Option<Div> {
    if !draws_caption(window) {
        return None;
    }
    let button = |name, glyph, area| {
        caption_button(name, glyph, area, |window, _| window.remove_window(), theme)
            // On Windows a press is the system's, and the keyboard has the system's own keys.
            .when(!cfg!(target_os = "windows"), |button| button.tab_index(0))
            .focus_visible(|style| style.bg(theme.colors.fill_strong))
    };
    let close = button("Close", Icon::Close, WindowControlArea::Close).rounded_tr(corner);
    Some(
        div()
            .absolute()
            .top_0()
            .right_0()
            .flex()
            .when(window.window_controls().minimize, |row| {
                row.child(button(
                    "Minimize",
                    Icon::WindowMinimize,
                    WindowControlArea::Min,
                ))
            })
            .child(close),
    )
}

/// What Close does to the main window. The Mac's is put away and not closed, whoever draws the button.
fn close_main(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "macos")]
    {
        crate::backgrounds::Backgrounds::shared(cx).update(cx, |view, cx| view.adjust(false, cx));
        crate::mac::put_away(window);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cx;
        window.remove_window();
    }
}

fn caption_button(
    name: &'static str,
    glyph: Icon,
    area: WindowControlArea,
    close: fn(&mut Window, &mut App),
    theme: &Theme,
) -> Stateful<Div> {
    let hover = if area == WindowControlArea::Close {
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
            button.on_click(move |_, window, cx| match area {
                WindowControlArea::Min => window.minimize_window(),
                WindowControlArea::Max => window.zoom_window(),
                WindowControlArea::Close => close(window, cx),
                WindowControlArea::Drag => {}
            })
        })
}

/// The edges to resize by and a hairline round the window, where a Linux desktop leaves both to
/// the application, whose corners are `radius` round. Everywhere else the system has them.
pub fn edges(window: &Window, theme: &Theme, radius: gpui::Pixels) -> Vec<AnyElement> {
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
        .rounded(radius)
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
    use gpui::{point, Entity, Modifiers, Render, StyleRefinement, TestAppContext};

    use super::*;

    #[test]
    fn only_a_linux_window_without_a_title_bar_asks_for_the_window_menu() {
        let ours = Decorations::Client {
            tiling: Default::default(),
        };
        assert!(offers_window_menu(true, ours));
        assert!(!offers_window_menu(true, Decorations::Server));
        assert!(!offers_window_menu(false, ours));
    }

    struct Band;

    impl Render for Band {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let button = div().id("button").size(px(30.)).on_click(|_, _, _| {});
            div()
                .size_full()
                .child(drag_band("band", window, cx).child(on_band(button).w(px(30.))))
        }
    }

    /// Draws the band again only when it changes, as the shell does its page.
    struct Kept(Entity<Band>);

    impl Render for Kept {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let whole = StyleRefinement::default().size_full();
            div()
                .size_full()
                .child(gpui::AnyView::from(self.0.clone()).cached(whole))
        }
    }

    #[gpui::test]
    fn a_band_moves_the_window_except_under_its_controls(cx: &mut TestAppContext) {
        let (kept, cx) = cx.add_window_view(|_, cx| Kept(cx.new(|_| Band)));
        // The second and third time, the band is the one drawn before.
        for _ in 0..3 {
            cx.simulate_mouse_move(point(px(200.), px(20.)), None, Modifiers::default());
            let area = cx.update(|window, _| window.window_control_at_pointer());
            assert!(matches!(area, Some(WindowControlArea::Drag)));
            cx.simulate_mouse_move(point(px(15.), px(15.)), None, Modifiers::default());
            let area = cx.update(|window, _| window.window_control_at_pointer());
            assert!(area.is_none());
            kept.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
    }
}

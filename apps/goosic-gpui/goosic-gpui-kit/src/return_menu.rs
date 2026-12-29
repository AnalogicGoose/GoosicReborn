//! The way back to something, as a circle of glass that opens into a small menu.
//!
//! One surface is both, so what the listener presses is what opens: it draws up off its place like
//! a drop, clears what stands beside it, and only then spreads. It never lies over that neighbour,
//! because AppKit draws glass that overlaps glass in another layer, and a view that changes layer
//! is seen to blink.

use std::f32::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

use gpui::{
    canvas, div, point, prelude::*, px, quad, size, App, BorderStyle, Bounds, ClickEvent,
    ElementId, FocusHandle, Hsla, Pixels, Point, Role, SharedString, Window,
};

use crate::components::{
    draw_glyph, focus_ring, focus_state, picture, text, Artwork, Glyph, OnClick,
};
use crate::glass::glass_surface_rounded;
use crate::icons::Icon;
use crate::motion::{appear, follow, hover_fill, touched};
use crate::overlay::tooltip;
use crate::tokens::{Glass, Motion, Radius, Space, TextRole, Theme};

/// Opens or closes it.
type OnOpen = Rc<dyn Fn(bool, &mut Window, &mut App)>;

const CIRCLE: f32 = 64.;
const COVER: f32 = 40.;
/// Round the cover, in the circle as in the menu, so it stays put while the glass opens.
const INSET: f32 = (CIRCLE - COVER) / 2.;
/// Round the menu's rows.
const EDGE: f32 = 6.;
const RETURN_ROW: f32 = COVER + (INSET - EDGE) * 2.;
const STAY_ROW: f32 = 36.;
const MENU_HEIGHT: f32 = EDGE * 2. + RETURN_ROW + 2. + STAY_ROW;
const MENU_RADIUS: f32 = 26.;
/// How much narrower the drop is halfway up.
const WAIST: f32 = 6.;

/// The part of `at` between `from` and `to`, eased at both ends.
fn stage(at: f32, from: f32, to: f32) -> f32 {
    let part = ((at - from) / (to - from)).clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// Where the glass is, from the bottom left corner of the circle's place, upwards.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    left: f32,
    bottom: f32,
    width: f32,
    height: f32,
    radius: f32,
}

/// `shown` is how far the circle has come out of its neighbour, `open` how far it is into being a
/// menu, `clear` how far up the menu stands and `swell` how large the pointer has made the circle.
/// Both springs run past their ends, and the glass gives with them.
fn shape(shown: f32, open: f32, clear: f32, widest: f32, swell: f32) -> Shape {
    let shown = shown.max(0.);
    if open <= 0. {
        // Falling back into place it is pressed a little flat.
        let side = CIRCLE * shown * swell * (1. + open * 0.8);
        let grown = CIRCLE * shown;
        return Shape {
            // It comes out of the neighbour on its right, and swells about its middle.
            left: CIRCLE - grown + (grown - side) / 2.,
            bottom: (CIRCLE - side) / 2.,
            width: side,
            height: side,
            radius: side / 2.,
        };
    }
    // The top leads and the foot follows, which is what draws the drop out.
    let bottom = clear * stage(open, 0., 0.45);
    let top = CIRCLE + (clear + MENU_HEIGHT - CIRCLE) * stage(open, 0., 0.55);
    let over = (open - 1.).max(0.);
    let height = top - bottom + over * 40.;
    let rising = stage(open, 0., 0.5);
    let waist = WAIST * 4. * rising * (1. - rising);
    let spread = ((open - 0.36) / 0.64).max(0.);
    let width = (CIRCLE + (widest - CIRCLE) * spread - waist).min(widest + 12.);
    let round = stage(open, 0.3, 1.);
    Shape {
        left: waist / 2.,
        bottom,
        width,
        height,
        radius: (CIRCLE / 2. + (MENU_RADIUS - CIRCLE / 2.) * round).min(width.min(height) / 2.),
    }
}

/// A point `along` a rounded rectangle's edge, clockwise from the end of its top left corner.
fn on_edge(bounds: Bounds<Pixels>, radius: f32, along: f32) -> Point<Pixels> {
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (across, down) = (width - radius * 2., height - radius * 2.);
    let corner = radius * FRAC_PI_2;
    let sides = [across, down, across, down];
    let mut left = along.rem_euclid((across + down + corner * 2.) * 2.);
    for (side, straight) in sides.into_iter().enumerate() {
        // Each side as if it were the top one, then turned about the middle.
        let turned = |x: f32, y: f32| {
            let (x, y) = match side {
                0 => (x, y),
                1 => (-y, x),
                2 => (-x, -y),
                _ => (y, -x),
            };
            bounds.center() + point(px(x), px(y))
        };
        let (half, reach) = match side % 2 {
            0 => (width / 2., height / 2.),
            _ => (height / 2., width / 2.),
        };
        if left <= straight {
            return turned(radius - half + left, -reach);
        }
        left -= straight;
        if left <= corner {
            let (sin, cos) = (left / radius.max(f32::EPSILON)).sin_cos();
            return turned(half - radius + radius * sin, radius - reach - radius * cos);
        }
        left -= corner;
    }
    bounds.origin + point(px(radius), px(0.))
}

/// Light that runs along the glass's rim, and its fainter reflection across from it, `at` of the
/// way along its run. It is nothing at either end.
fn glint(at: f32, radius: f32, light: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let around = (f32::from(bounds.size.width) + f32::from(bounds.size.height)) * 2.
                - radius * (8. - 2. * PI);
            let length = (around * 0.28).max(1.);
            let strength = 4. * at * (1. - at);
            for (start, share) in [(0., 1.), (around / 2., 0.55)] {
                let middle = start + around * (at * 0.62 - 0.12);
                for step in 0..=length as usize {
                    let step = step as f32;
                    let from_middle = (step / length - 0.5) * PI;
                    let lit = from_middle.cos().powi(3) * strength * share;
                    let place = on_edge(bounds, radius, middle + step - length / 2.);
                    // A bright line in a softer one.
                    for (across, alpha) in [(px(7.), 0.06), (px(2.), 0.7)] {
                        let half = across / 2.;
                        window.paint_quad(quad(
                            Bounds::new(place - point(half, half), size(across, across)),
                            half,
                            light.opacity(lit * alpha),
                            px(0.),
                            gpui::transparent_black(),
                            BorderStyle::Solid,
                        ));
                    }
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A circle with a cover in it that opens into two choices: return to what it shows, or stay.
/// It is laid at the bottom left corner of its place, and never closes itself.
#[derive(IntoElement)]
pub struct ReturnMenu {
    id: ElementId,
    title: SharedString,
    detail: SharedString,
    art: Artwork,
    shown: f32,
    open: f32,
    opened: bool,
    clear: Pixels,
    widest: Pixels,
    on_open: OnOpen,
    on_return: OnClick,
    on_stay: OnClick,
}

impl ReturnMenu {
    /// How large the circle is, and what stands between it and its neighbour.
    pub const CIRCLE: Pixels = px(CIRCLE);
    pub const GAP: Pixels = Space::S;
    const WIDEST: Pixels = px(300.);

    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        art: Artwork,
        on_open: impl Fn(bool, &mut Window, &mut App) + 'static,
        on_return: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_stay: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            detail: detail.into(),
            art,
            shown: 1.,
            open: 0.,
            opened: false,
            clear: px(0.),
            widest: Self::WIDEST,
            on_open: Rc::new(on_open),
            on_return: Rc::new(on_return),
            on_stay: Rc::new(on_stay),
        }
    }

    /// How far it has come out, and how far it is into being open. Whoever makes room for it moves
    /// with these, so they are given.
    pub fn at(mut self, shown: f32, open: f32) -> Self {
        self.shown = shown;
        self.open = open;
        self
    }

    /// Whether it is to be open, wherever it is on the way there.
    pub fn opened(mut self, opened: bool) -> Self {
        self.opened = opened;
        self
    }

    /// How far up the menu has to stand to clear what is beside the circle.
    pub fn clears(mut self, clear: Pixels) -> Self {
        self.clear = clear;
        self
    }

    /// The room there is for the menu.
    pub fn within(mut self, room: Pixels) -> Self {
        self.widest = Self::WIDEST.min(room);
        self
    }
}

/// Moves the keyboard into the menu as it opens and back to the circle as it closes.
fn hand_over(
    id: &ElementId,
    opened: bool,
    circle: &FocusHandle,
    rows: [&FocusHandle; 2],
    window: &mut Window,
    cx: &mut App,
) {
    let was = window.use_keyed_state((id.clone(), "was-open"), cx, |_, _| false);
    if was.update(cx, |was, _| std::mem::replace(was, opened)) == opened {
        return;
    }
    if opened {
        rows[0].focus(window, cx);
    } else if rows.iter().any(|row| row.is_focused(window)) {
        circle.focus(window, cx);
    }
}

impl RenderOnce for ReturnMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let id = self.id.clone();
        let part = |name: &'static str| ElementId::from((id.clone(), name));
        let (stay, back) = (part("stay"), part("return"));
        let (circle_focus, circle_ring) = focus_state(&self.id, window, cx);
        let (back_focus, back_ring) = focus_state(&back, window, cx);
        let (stay_focus, stay_ring) = focus_state(&stay, window, cx);
        let rows = [&back_focus, &stay_focus];
        hand_over(&self.id, self.opened, &circle_focus, rows, window, cx);

        let (touch, watch) = touched(&self.id, window, cx);
        let up = |on: bool| if on { 1. } else { 0. };
        let over = up(touch.over && !self.opened);
        // A light as it arrives, one as the pointer reaches it, and one as it opens or closes.
        let glints = [
            appear(part("glint-arrives"), Motion::Glint, window, cx),
            follow(part("glint-over"), over, Motion::Glint, window, cx),
            follow(
                part("glint-opens"),
                up(self.opened),
                Motion::Glint,
                window,
                cx,
            ),
        ];

        let Self { shown, open, .. } = self;
        let resting = (1. - open.abs()).clamp(0., 1.);
        let swell = (1. + 0.05 * touch.hover * resting) * touch.scale(0.88);
        let widest = f32::from(self.widest);
        let clear = f32::from(self.clear);
        let at = shape(shown, open, clear, widest, swell);
        // The cover shrinks with the circle and keeps its size in the menu.
        let scale = if open <= 0. { at.width / CIRCLE } else { 1. };
        let cover = px(COVER * scale);
        let square = stage(open, 0.3, 0.9);
        let cover_radius = cover / 2. + (Radius::ARTWORK - cover / 2.) * square;
        let words = stage(open, 0.55, 1.);
        let circled = 1. - stage(open, 0., 0.5);
        let radius = px(at.radius);

        let label: SharedString = match self.detail.is_empty() {
            true => self.title.clone(),
            false => format!("{}. {}", self.title, self.detail).into(),
        };
        let line = |role: TextRole, words: SharedString| text(role, &theme).truncate().child(words);
        let row_radius = px(MENU_RADIUS - EDGE);
        let row = |id: ElementId, label: SharedString, focus: &FocusHandle| {
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .absolute()
                .left(px(EDGE))
                .w(self.widest - px(EDGE * 2.))
                .flex()
                .items_center()
                .rounded(row_radius)
                .cursor_pointer()
                .track_focus(focus)
        };
        let opened = self.opened;
        let lit = |id: &ElementId| hover_fill(id, row_radius, theme.colors.fill_hover);
        let (back_lit, stay_lit) = (lit(&back), lit(&stay));
        let (close_out, close_key) = (self.on_open.clone(), self.on_open.clone());
        let step = [back_focus.clone(), stay_focus.clone()];
        let (on_return, on_stay, on_open) = (self.on_return, self.on_stay, self.on_open);

        // The rows are laid at the menu's full width, and the glass opens over them. They are there
        // from the first frame, or the keyboard would have nothing to land on.
        let menu = (opened || open > 0.).then(|| {
            div()
                .id(part("menu"))
                .role(Role::Menu)
                .aria_label(self.title.clone())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .opacity(words)
                // Closing, it is only a picture of a menu.
                .when(opened, |menu| {
                    menu.on_mouse_down_out(move |_, window, cx| close_out(false, window, cx))
                        .on_key_down(move |event, window, cx| {
                            match event.keystroke.key.as_str() {
                                "escape" => close_key(false, window, cx),
                                "up" | "down" => {
                                    let next = usize::from(step[0].is_focused(window));
                                    step[next].focus(window, cx);
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                        })
                })
                .child(
                    row(back, label.clone(), &back_focus)
                        .debug_selector(|| "way-back-return".into())
                        .top(px(EDGE))
                        .h(px(RETURN_ROW))
                        .pl(px(INSET - EDGE + COVER) + Space::M)
                        .pr(Space::M)
                        .child(back_lit)
                        .when(opened, |row| {
                            row.on_click(move |event, window, cx| on_return(event, window, cx))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(line(TextRole::Body, self.title.clone()))
                                .when(!self.detail.is_empty(), |words| {
                                    words.child(line(TextRole::Secondary, self.detail.clone()))
                                }),
                        )
                        .when(back_ring, |row| row.child(focus_ring(&theme, row_radius))),
                )
                .child(
                    row(stay, "Stay with this queue".into(), &stay_focus)
                        .debug_selector(|| "way-back-stay".into())
                        .top(px(EDGE + RETURN_ROW + 2.))
                        .h(px(STAY_ROW))
                        .child(stay_lit)
                        .when(opened, |row| {
                            row.on_click(move |event, window, cx| on_stay(event, window, cx))
                        })
                        .child(
                            // Under the cover's middle.
                            div()
                                .flex()
                                .flex_none()
                                .justify_center()
                                .ml(px(INSET - EDGE))
                                .w(px(COVER))
                                .mr(Space::M)
                                .child(draw_glyph(
                                    Glyph::Icon(Icon::Close),
                                    px(14.),
                                    theme.colors.text_secondary,
                                )),
                        )
                        .child(line(TextRole::Body, "Stay with this queue".into()))
                        .when(stay_ring, |row| row.child(focus_ring(&theme, row_radius))),
                )
        });

        let closed = !opened && shown > 0.5;
        div()
            .absolute()
            .left(px(at.left))
            .bottom(px(at.bottom))
            .w(px(at.width))
            .h(px(at.height))
            .rounded(radius)
            .opacity((shown * 3.).clamp(0., 1.))
            .occlude()
            .child(glass_surface_rounded(Glass::PlayerPill, radius, &theme))
            .children(menu)
            .child(
                // Over the row it belongs to, and pressed through.
                div()
                    .absolute()
                    .top(px(INSET * scale))
                    .left(px(INSET * scale))
                    .size(cover)
                    .child(picture(self.art, (cover, cover), cover_radius, &theme))
                    .when(circled > 0., |art| {
                        art.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(cover_radius)
                                .opacity(circled)
                                .bg(gpui::black().opacity(0.34 + 0.12 * touch.hover))
                                .child(draw_glyph(
                                    Glyph::Icon(Icon::Back),
                                    cover * 0.55,
                                    gpui::white(),
                                )),
                        )
                    }),
            )
            .when(closed, |glass| {
                glass.child(
                    div()
                        .id(self.id)
                        .debug_selector(|| "way-back".into())
                        .role(Role::Button)
                        .aria_label(label)
                        .aria_expanded(false)
                        .tooltip(tooltip(self.title))
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(radius)
                        .cursor_pointer()
                        .track_focus(&circle_focus)
                        .child(watch)
                        .on_click(move |_, window, cx| on_open(true, window, cx))
                        .when(circle_ring, |circle| {
                            circle.child(focus_ring(&theme, radius))
                        }),
                )
            })
            .when(
                !theme.performance && !theme.reduce_transparency && !theme.reduce_motion,
                |glass| {
                    let lit = glints
                        .into_iter()
                        .filter(|light| *light > 0. && *light < 1.);
                    glass.children(lit.map(|light| glint(light, at.radius, gpui::white())))
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLEAR: f32 = 72.;
    const WIDEST: f32 = 300.;

    fn along() -> impl Iterator<Item = Shape> {
        (-10..=110).map(|step| shape(1., step as f32 / 100., CLEAR, WIDEST, 1.))
    }

    #[test]
    fn it_rests_as_a_circle_and_opens_as_the_menu() {
        let circle = shape(1., 0., CLEAR, WIDEST, 1.);
        assert_eq!((circle.left, circle.bottom), (0., 0.));
        assert_eq!((circle.width, circle.height), (CIRCLE, CIRCLE));
        assert_eq!(circle.radius, CIRCLE / 2.);
        let menu = shape(1., 1., CLEAR, WIDEST, 1.);
        assert_eq!((menu.left, menu.bottom), (0., CLEAR));
        assert_eq!((menu.width, menu.height), (WIDEST, MENU_HEIGHT));
    }

    #[test]
    fn it_never_lies_over_what_stands_beside_it() {
        let gap = f32::from(ReturnMenu::GAP);
        for at in along() {
            let beside = at.bottom < CIRCLE;
            assert!(!beside || at.left + at.width < CIRCLE + gap, "{at:?}");
        }
        for shown in 0..=108 {
            let at = shape(shown as f32 / 100., 0., CLEAR, WIDEST, 1.05);
            assert!(at.left + at.width < CIRCLE + gap, "{at:?}");
        }
    }

    #[test]
    fn it_moves_without_a_jump() {
        let shapes: Vec<_> = along().collect();
        for pair in shapes.windows(2) {
            let [from, to] = pair else { unreachable!() };
            for (from, to) in [
                (from.bottom, to.bottom),
                (from.width, to.width),
                (from.height, to.height),
                (from.radius, to.radius),
            ] {
                assert!((from - to).abs() < 6., "{pair:?}");
            }
        }
    }

    #[test]
    fn the_light_keeps_to_the_rim() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(64.), px(64.)));
        for step in 0..400 {
            let from_middle = on_edge(bounds, 32., step as f32) - bounds.center();
            let reach = f32::from(from_middle.x).hypot(f32::from(from_middle.y));
            assert!((reach - 32.).abs() < 0.01, "{step}: {reach}");
        }
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(100.)));
        let mut last = on_edge(bounds, 26., 0.);
        for step in 1..=1600 {
            let next = on_edge(bounds, 26., step as f32 / 2.);
            let moved = next - last;
            assert!(
                f32::from(moved.x).hypot(f32::from(moved.y)) < 0.51,
                "{step}"
            );
            last = next;
        }
    }
}

//! The way back to something, as a circle of glass that opens into a small menu.
//!
//! One surface is both, so what the listener presses is what opens. It is a drop of its neighbour's
//! glass: it is drawn out of it, held by a neck that thins and snaps, and it opens the same way,
//! joining the neighbour again before it rises off it and spreads. Going back it does all that in
//! reverse. The neighbour paints the drop, through a [`GlassJoin`], because two glasses cannot run
//! into each other.

use std::f32::consts::{FRAC_PI_2, PI};
use std::rc::Rc;

use gpui::{
    canvas, div, point, prelude::*, px, quad, size, App, BorderStyle, Bounds, ClickEvent,
    ElementId, FocusHandle, Hsla, Pixels, Point, Role, SharedString, Window,
};

use crate::components::{
    draw_glyph, focus_ring, focus_state, picture, text, Artwork, Glyph, OnClick,
};
use crate::glass::GlassJoin;
use crate::icons::Icon;
use crate::motion::{appear, follow, hover_fill, touched};
use crate::overlay::label_above;
use crate::tokens::{Motion, Radius, Space, TextRole, Theme};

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
/// How far it and its neighbour reach for each other while they are one.
const MELT: f32 = 58.;
/// How much of its size the neck takes from it.
const PINCH: f32 = 0.2;
/// How far past its place and its size the menu springs before it falls back: up, taller, wider.
const LIFT: f32 = 90.;
const STRETCH: f32 = 110.;
const OVERSPREAD: f32 = 16.;

/// The part of `at` between `from` and `to`, eased at both ends.
fn stage(at: f32, from: f32, to: f32) -> f32 {
    let part = ((at - from) / (to - from)).clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// The room it moves in. See the builder of the same names.
#[derive(Clone, Copy, Debug)]
struct Room {
    from: Point<f32>,
    clear: f32,
    widest: f32,
}

/// Where the glass is, from the bottom left corner of the circle's place, upwards.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    left: f32,
    bottom: f32,
    width: f32,
    height: f32,
    radius: f32,
    /// How far it and its neighbour reach for each other: see [`GlassJoin::drop`].
    melt: f32,
}

/// `shown` is how far the circle has come out of its neighbour, `open` how far it is into being a
/// menu and `swell` how large the pointer has made the circle. Both springs run past their ends,
/// and the glass gives with them.
///
/// The two are one liquid only on the way. Lying inside its neighbour a drop that melts would swell
/// the edge, and at rest the two are apart.
fn shape(shown: f32, open: f32, room: Room, swell: f32) -> Shape {
    let shown = shown.max(0.);
    if open <= 0. {
        // The neck takes glass from the circle, which fills out again once it has let go.
        let drawn = stage(shown, 0.25, 0.8) * (1. - stage(shown, 0.86, 1.));
        // While they still overlap, only as much as fills the notch between two round ends. More
        // would stand up from the edge as a hump.
        let half = CIRCLE / 2.;
        let apart = (room.from.x.hypot(room.from.y) * shown / 2.).min(half);
        let notch = half - (half * half - apart * apart).sqrt();
        let melt = (notch * 3.2).min(MELT);
        // Falling back into place it is pressed a little flat.
        let side = CIRCLE * swell * (1. + open * 0.8) * (1. - PINCH * drawn);
        let inset = (CIRCLE - side) / 2.;
        return Shape {
            left: room.from.x * (1. - shown) + inset,
            bottom: inset - room.from.y * (1. - shown),
            width: side,
            height: side,
            radius: side / 2.,
            melt: melt * (1. - stage(shown, 0.84, 1.)),
        };
    }
    // Rising and spreading are one movement along a curve: it sets off upwards, and all the way it
    // turns towards the side. The spring alone paces it, so nothing in it starts or stops halfway.
    let along = open.min(1.);
    let rise = (along * FRAC_PI_2).sin();
    let spread = open.powf(1.5);
    // The foot comes up first, out of the way of the neighbour it passes over.
    let foot = room.clear * (1. - (1. - along).powi(4));
    let top = CIRCLE + (room.clear + MENU_HEIGHT - CIRCLE) * rise;
    // What the spring runs past its end carries the whole menu with it. It had come to rest upwards,
    // so it starts gently, while the spread is still on its way and only slows.
    let past = (open - 1.).max(0.);
    let over = past * past / (past + 0.02);
    let height = top - foot + over * STRETCH;
    let spread = CIRCLE + (room.widest - CIRCLE) * spread;
    let width = if past > 0. {
        room.widest + OVERSPREAD * (1. - ((room.widest - spread) / OVERSPREAD).exp())
    } else {
        spread
    };
    let radius = CIRCLE / 2. + (MENU_RADIUS - CIRCLE / 2.) * along;
    Shape {
        left: 0.,
        bottom: foot + over * LIFT,
        width,
        height,
        radius: radius.min(width.min(height) / 2.),
        // It reaches back for its neighbour, is drawn up out of it, and lets go on the way.
        melt: MELT * stage(open, 0., 0.12) * (1. - stage(open, 0.26, 0.5)),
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
    from: Point<Pixels>,
    clear: Pixels,
    widest: Pixels,
    join: GlassJoin,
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
            from: point(Self::CIRCLE + Self::GAP, px(0.)),
            clear: px(0.),
            widest: Self::WIDEST,
            join: GlassJoin::default(),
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

    /// What it shares with the glass it comes out of, which is given the same.
    pub fn joined(mut self, join: &GlassJoin) -> Self {
        self.join = join.clone();
        self
    }

    /// Where in its neighbour it comes from, to the right of its place and down.
    pub fn comes_from(mut self, from: Point<Pixels>) -> Self {
        self.from = from;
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
        let room = Room {
            from: self.from.map(f32::from),
            clear: f32::from(self.clear),
            widest: f32::from(self.widest),
        };
        let at = shape(shown, open, room, swell);
        // The cover shrinks with the circle and keeps its size in the menu.
        let scale = if open <= 0. { at.width / CIRCLE } else { 1. };
        let cover = px(COVER * scale);
        let square = stage(open, 0.1, 0.9);
        let cover_radius = cover / 2. + (Radius::ARTWORK - cover / 2.) * square;
        let words = stage(open, 0.4, 0.95);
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
            // What it holds comes up as it leaves what its neighbour holds.
            .opacity(stage(shown, 0.3, 0.75))
            .occlude()
            .child(self.join.drop(radius, px(at.melt), &theme))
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
                // Beside the pointer, as a tooltip is, it would lie over the neighbour's buttons.
                let named = touch.hover * resting;
                let above = (named > 0.)
                    .then(|| label_above(self.title, ReturnMenu::GAP, self.widest, window, cx));
                glass
                    .children(above.map(|above| above.opacity(named)))
                    .child(
                        div()
                            .id(self.id)
                            .debug_selector(|| "way-back".into())
                            .role(Role::Button)
                            .aria_label(label)
                            .aria_expanded(false)
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(radius)
                            .cursor_pointer()
                            .track_focus(&circle_focus)
                            .child(watch)
                            .on_click(move |_, window, cx| on_open(true, window, cx))
                            // Round a drop that is still held by its neck it would cut through the glass.
                            .when(circle_ring && open < 0.05 && at.melt <= 0., |circle| {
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
                    // A rim that runs into its neighbour's has none of its own to light.
                    let light = gpui::white().opacity((1. - at.melt / 20.).max(0.));
                    glass.children(lit.map(|at_run| glint(at_run, at.radius, light)))
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room {
        from: Point { x: 72., y: 0. },
        clear: 72.,
        widest: 300.,
    };

    fn along() -> impl Iterator<Item = Shape> {
        (-10..=110).map(|step| shape(1., step as f32 / 100., ROOM, 1.))
    }

    #[test]
    fn it_rests_as_a_circle_and_opens_as_the_menu() {
        let circle = shape(1., 0., ROOM, 1.);
        assert_eq!((circle.left, circle.bottom), (0., 0.));
        assert_eq!((circle.width, circle.height), (CIRCLE, CIRCLE));
        assert_eq!(circle.radius, CIRCLE / 2.);
        let menu = shape(1., 1., ROOM, 1.);
        assert_eq!((menu.left, menu.bottom), (0., ROOM.clear));
        assert_eq!((menu.width, menu.height), (ROOM.widest, MENU_HEIGHT));
    }

    /// Between it and a neighbour whose left end is as round as it is.
    fn gap(at: Shape) -> f32 {
        let end = point(
            CIRCLE + f32::from(ReturnMenu::GAP) + CIRCLE / 2.,
            CIRCLE / 2.,
        );
        let near = at.radius;
        let x = end.x.min(at.left + at.width - near).max(at.left + near);
        let y = end
            .y
            .min(at.bottom + at.height - near)
            .max(at.bottom + near);
        (end.x - x).hypot(end.y - y) - near - CIRCLE / 2.
    }

    #[test]
    fn it_is_drawn_out_of_its_neighbour_and_lets_go() {
        // Inside, it is the neighbour's own end and leaves the edge as it was.
        let inside = shape(0., 0., ROOM, 1.);
        assert_eq!((inside.left, inside.width, inside.melt), (72., CIRCLE, 0.));
        // Clear of the neighbour a neck still holds it, and it snaps once.
        let joined = |at: Shape| gap(at) < at.melt / 2.;
        let out: Vec<_> = (0..=110)
            .map(|step| shape(step as f32 / 100., 0., ROOM, 1.))
            .filter(|at| gap(*at) > 0.)
            .collect();
        assert!(out.iter().filter(|at| joined(**at)).count() >= 5);
        assert_eq!(
            out.windows(2)
                .filter(|at| joined(at[0]) != joined(at[1]))
                .count(),
            1
        );
        // At rest they are two, whether it is a circle or a menu.
        for open in [0., 1.] {
            assert_eq!(shape(1., open, ROOM, 1.).melt, 0.);
        }
    }

    #[test]
    fn it_opens_out_of_its_neighbour_too() {
        let joined: Vec<_> = along().map(|at| gap(at) < at.melt / 2.).collect();
        assert!(joined.iter().filter(|joined| **joined).count() >= 15);
        let changes = joined.windows(2).filter(|at| at[0] != at[1]).count();
        assert_eq!(changes, 2, "{joined:?}");
    }

    #[test]
    fn it_opens_along_one_curve() {
        let middle = |at: Shape| (at.left + at.width / 2., at.bottom + at.height / 2.);
        let corner = |at: Shape| (at.left + at.width, at.bottom + at.height);
        for of in [middle, corner] {
            let path: Vec<_> = (0..=50)
                .map(|step| of(shape(1., step as f32 / 50., ROOM, 1.)))
                .collect();
            let headings: Vec<_> = path
                .windows(2)
                .map(|at| (at[1].1 - at[0].1).atan2(at[1].0 - at[0].0).to_degrees())
                .collect();
            // Up at first and sideways at last, turning one way and never at a corner.
            assert!(headings[0] > 60. && headings[49] < 20., "{headings:?}");
            for turn in headings.windows(2).map(|at| at[0] - at[1]) {
                assert!((-1. ..9.).contains(&turn), "{turn}: {headings:?}");
            }
            // Halfway up it is well on its way to the side.
            let (from, to) = (path[0], path[50]);
            let half = path
                .iter()
                .find(|at| at.1 - from.1 >= (to.1 - from.1) / 2.)
                .unwrap();
            assert!((half.0 - from.0) / (to.0 - from.0) > 0.1, "{half:?}");
        }
    }

    #[test]
    fn it_springs_past_the_menu_once_and_falls_back() {
        let menu = shape(1., 1., ROOM, 1.);
        let ms = Motion::Morph.settles().as_millis() as u64;
        let tops: Vec<_> = (0..ms)
            .step_by(4)
            .filter_map(|at| Motion::Morph.progress(std::time::Duration::from_millis(at)))
            .map(|open| shape(1., open, ROOM, 1.))
            .collect();
        let most = |of: fn(&Shape) -> f32| tops.iter().map(of).fold(0., f32::max);
        // Enough to be seen, and not so much that it is a toy.
        let up = most(|at| at.bottom + at.height) - menu.bottom - menu.height;
        assert!((8. ..18.).contains(&up), "{up}");
        let wider = most(|at| at.width) - menu.width;
        assert!((8. ..OVERSPREAD).contains(&wider), "{wider}");
        // It never comes down onto its neighbour, and it ends where it belongs.
        assert!(tops
            .iter()
            .filter(|at| at.width > menu.width)
            .all(|at| at.bottom >= menu.bottom));
        let last = tops.last().unwrap();
        assert!((last.width - menu.width).abs() < 1.5, "{last:?}");
        assert!((last.height - menu.height).abs() < 0.5, "{last:?}");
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

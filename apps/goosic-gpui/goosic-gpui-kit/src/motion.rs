//! Motion that components and screens share: a value that eases to its target, a fill under the
//! pointer, a press, and a marker that slides to whichever entry is chosen.
//!
//! Each remembers where it started and when, never a frame count, so a slow frame or a hidden
//! window lands in the right place. Nothing asks for another frame once it has arrived, so an
//! idle window draws nothing. Under reduced motion all of it is where it is going at once.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, fill, point, prelude::*, px, AnyElement, App, Bounds, BoxShadow, ElementId,
    Hitbox, HitboxBehavior, Hsla, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Rgba, Window,
};

use crate::tokens::{Motion, Theme, TAB_OPACITY};

/// A value on its way to `to`, for motion that no single element holds. [`follow`] and the rest
/// keep one for the element with their id.
#[derive(Clone, Copy, Debug)]
pub struct Course {
    from: f32,
    to: f32,
    motion: Motion,
    began: Instant,
    delay: Duration,
}

impl Course {
    pub fn resting(at: f32) -> Self {
        Self {
            from: at,
            to: at,
            motion: Motion::Hover,
            began: Instant::now(),
            delay: Duration::ZERO,
        }
    }

    /// Where it is going.
    pub fn to(&self) -> f32 {
        self.to
    }

    /// Where it is, and whether it has arrived.
    pub fn at(&self, now: Instant) -> (f32, bool) {
        if self.from == self.to {
            return (self.to, true);
        }
        let elapsed = now.saturating_duration_since(self.began);
        match self.motion.progress(elapsed.saturating_sub(self.delay)) {
            Some(part) => (self.from + (self.to - self.from) * part, false),
            None => (self.to, true),
        }
    }

    /// Turns towards `to` from wherever it is now, so an interrupted motion never jumps.
    pub fn turn(&mut self, to: f32, motion: Motion, delay: Duration, now: Instant) {
        if self.to != to {
            *self = Self {
                from: self.at(now).0,
                to,
                motion,
                began: now,
                delay,
            };
        }
    }
}

fn ease(
    id: ElementId,
    start: f32,
    target: f32,
    (motion, delay): (Motion, Duration),
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let still = cx.global::<Theme>().reduce_motion;
    let course = window.use_keyed_state((id, "motion"), cx, |_, _| Course::resting(start));
    let now = Instant::now();
    let (at, arrived) = course.update(cx, |course, _| {
        if still {
            *course = Course::resting(target);
        } else {
            course.turn(target, motion, delay, now);
        }
        course.at(now)
    });
    if !arrived {
        window.request_animation_frame();
    }
    at
}

/// `target`, eased to whenever it changes. It starts where it is first asked to be.
///
/// The value lives for as long as the element with this id is drawn.
pub fn follow(
    id: impl Into<ElementId>,
    target: f32,
    motion: Motion,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    ease(
        id.into(),
        target,
        target,
        (motion, Duration::ZERO),
        window,
        cx,
    )
}

/// As [`follow`], but each change waits for `delay` first: a row further down the list.
pub fn follow_after(
    id: impl Into<ElementId>,
    target: f32,
    motion: Motion,
    delay: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    ease(id.into(), target, target, (motion, delay), window, cx)
}

/// From 0 to 1, from the first time this id is drawn.
pub fn appear(id: impl Into<ElementId>, motion: Motion, window: &mut Window, cx: &mut App) -> f32 {
    ease(id.into(), 0., 1., (motion, Duration::ZERO), window, cx)
}

/// As [`appear`], after `delay`.
pub fn appear_after(
    id: impl Into<ElementId>,
    motion: Motion,
    delay: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    ease(id.into(), 0., 1., (motion, delay), window, cx)
}

/// Something of a page that rises into place as the page arrives (UI_DESIGN.md, Motion).
#[derive(IntoElement)]
pub struct Arrive {
    id: ElementId,
    motion: Motion,
    rise: Pixels,
    delay: Duration,
    fills: bool,
    child: AnyElement,
}

pub fn arrive(id: impl Into<ElementId>, rise: Pixels, child: impl IntoElement) -> Arrive {
    Arrive {
        id: id.into(),
        motion: Motion::PageArrival,
        rise,
        delay: Duration::ZERO,
        fills: false,
        child: child.into_any_element(),
    }
}

impl Arrive {
    /// As large as its parent, for a whole panel.
    pub fn fills(mut self) -> Self {
        self.fills = true;
        self
    }

    /// Comes in as a picker's choice does rather than as a page.
    pub fn as_tab(mut self) -> Self {
        self.motion = Motion::TabContent;
        self
    }

    /// Waits as long as a section this far down the page does.
    pub fn nth(mut self, place: usize) -> Self {
        self.delay = arrival_delay(place);
        self
    }
}

/// Each section follows the one above it, as far down as a window shows.
pub fn arrival_delay(place: usize) -> Duration {
    Duration::from_millis(35 * place.min(5) as u64)
}

impl RenderOnce for Arrive {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = (self.id, "arrival");
        let at = appear_after(id, self.motion, self.delay, window, cx);
        // A picker's list takes another's place at once, so it starts part lit: from nothing the
        // window would blink between the two.
        let from = if self.motion == Motion::TabContent {
            TAB_OPACITY
        } else {
            0.
        };
        div()
            .relative()
            .top(self.rise * (1. - at))
            .opacity(from + (1. - from) * at)
            .when(self.fills, |whole| whole.size_full())
            .child(self.child)
    }
}

/// Between two colours, as they are drawn rather than around the colour wheel.
pub fn blend(from: Hsla, to: Hsla, part: f32) -> Hsla {
    let (from, to, part) = (Rgba::from(from), Rgba::from(to), part.clamp(0., 1.));
    let between = |from: f32, to: f32| from + (to - from) * part;
    Rgba {
        r: between(from.r, to.r),
        g: between(from.g, to.g),
        b: between(from.b, to.b),
        a: between(from.a, to.a),
    }
    .into()
}

// ── The pointer ─────────────────────────────────────────────────────────────────────────────

thread_local! {
    /// A page is sliding beneath a pointer that rests. Nothing lights up until it moves, as on
    /// the Mac: otherwise every row that passes flashes, and every frame has more to draw.
    static SLIDING: Cell<bool> = const { Cell::new(false) };
}

/// Called by whatever scrolls.
pub fn page_slides() {
    SLIDING.set(true);
}

fn under_pointer(hitbox: &Hitbox, window: &Window) -> bool {
    !SLIDING.get() && hitbox.is_hovered(window)
}

/// Whether the pointer is over a control, and how far its light and its press have come.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touched {
    /// The pointer is over it now.
    pub over: bool,
    /// 0 to 1.
    pub hover: f32,
    /// 0 to 1, and a little below 0 as a release springs back.
    pub press: f32,
}

impl Touched {
    /// How large something pressed is drawn, when a full press shrinks it to `least`.
    pub fn scale(self, least: f32) -> f32 {
        1. - self.press * (1. - least)
    }
}

/// Watches the pointer over the element it is laid in. The element is `relative`, and takes the
/// second part as its first child.
pub fn touched(id: &ElementId, window: &mut Window, cx: &mut App) -> (Touched, impl IntoElement) {
    let state = window.use_keyed_state((id.clone(), "touched"), cx, |_, _| (false, false));
    let (over, down) = *state.read(cx);
    let at = |on: bool| if on { 1. } else { 0. };
    let touched = Touched {
        over,
        hover: follow((id.clone(), "hover"), at(over), Motion::Hover, window, cx),
        press: follow((id.clone(), "press"), at(down), Motion::Press, window, cx),
    };
    let watch = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            // The page may have slid from under the pointer since the last frame.
            let now = under_pointer(&hitbox, window);
            if state.read(cx).0 != now {
                state.update(cx, |state, _| state.0 = now);
                window.request_animation_frame();
            }
            let (moves, presses, lifts) = (state.clone(), state.clone(), state);
            let over = hitbox.clone();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                SLIDING.set(false);
                let now = over.is_hovered(window);
                if moves.read(cx).0 != now {
                    moves.update(cx, |state, cx| {
                        state.0 = now;
                        cx.notify();
                    });
                }
            });
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.capture() && event.button == MouseButton::Left && hitbox.is_hovered(window)
                {
                    presses.update(cx, |state, cx| {
                        state.1 = true;
                        cx.notify();
                    });
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase.capture() && lifts.read(cx).1 {
                    lifts.update(cx, |state, cx| {
                        state.1 = false;
                        cx.notify();
                    });
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    (touched, watch)
}

/// A fill that eases in under the pointer and out behind it. The element is `relative`, and has
/// this among its first children. Unlike [`touched`] it is drawn without laying anything out
/// again, which is what a list of hundreds of rows needs.
pub fn hover_fill(id: &ElementId, radius: Pixels, color: Hsla) -> impl IntoElement {
    let id = id.clone();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, cx| {
            let over = under_pointer(&hitbox, window);
            let at = follow(
                (id, "hover-fill"),
                if over { 1. } else { 0. },
                Motion::Hover,
                window,
                cx,
            );
            if at > 0. {
                window.paint_quad(fill(bounds, color.opacity(at)).corner_radii(radius));
            }
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                if phase.capture() {
                    SLIDING.set(false);
                    if hitbox.is_hovered(window) != over {
                        window.refresh();
                    }
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

// ── The marker ──────────────────────────────────────────────────────────────────────────────

/// How a marker is drawn.
#[derive(Clone)]
pub struct MarkerStyle {
    pub color: Hsla,
    pub radius: Pixels,
    pub shadow: Vec<BoxShadow>,
}

/// The fill behind the chosen entry of a list or a picker. It stretches towards the next one
/// chosen, and its trailing edge catches up (UI_DESIGN.md, Motion).
///
/// Lay [`Marker::track`] first in the element that holds the entries, and scrolls with them, and
/// [`Marker::here`] in the chosen entry. Both need a `relative` parent.
#[derive(Clone, Default)]
pub struct Marker(Rc<Cell<Option<Bounds<Pixels>>>>);

impl Marker {
    /// Marks its parent as the chosen entry.
    pub fn here(&self) -> impl IntoElement {
        let place = self.0.clone();
        canvas(move |bounds, _, _| place.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }

    pub fn track(&self, id: impl Into<ElementId>, style: MarkerStyle) -> impl IntoElement {
        self.draw(id.into(), style, None)
    }

    /// As [`Marker::track`], but the fill travels in one piece, as the Mac's picker does: both
    /// edges share one motion, so it only changes size as far as the entries differ.
    pub fn slide(&self, id: impl Into<ElementId>, style: MarkerStyle) -> impl IntoElement {
        self.draw(id.into(), style, Some(Motion::Segment))
    }

    fn draw(&self, id: ElementId, style: MarkerStyle, whole: Option<Motion>) -> impl IntoElement {
        let place = self.0.clone();
        // Every entry has been placed by the time anything is painted.
        canvas(
            |_, _, _| {},
            move |field, _, window, cx| {
                let Some(to) = place.take() else { return };
                let edges = [
                    to.left() - field.left(),
                    to.top() - field.top(),
                    to.right() - field.left(),
                    to.bottom() - field.top(),
                ]
                .map(f32::from);
                let last = window.use_keyed_state((id.clone(), "marked"), cx, |_, _| edges);
                let before = last.update(cx, |last, _| std::mem::replace(last, edges));
                let mut drawn = [0.; 4];
                for (edge, name) in ["left", "top", "right", "bottom"].into_iter().enumerate() {
                    // The far edges lead a move right or down, and the near ones a move back.
                    let leads = (edges[edge] > before[edge]) == (edge >= 2);
                    let motion = whole.unwrap_or(if leads {
                        Motion::MarkerLeads
                    } else {
                        Motion::MarkerFollows
                    });
                    drawn[edge] = follow((id.clone(), name), edges[edge], motion, window, cx);
                }
                let [left, top, right, bottom] = drawn.map(px);
                let corner = point(field.left() + left, field.top() + top);
                let bounds =
                    Bounds::from_corners(corner, point(field.left() + right, field.top() + bottom));
                if !style.shadow.is_empty() {
                    let corners =
                        gpui::Corners::all(style.radius).clamp_radii_for_quad_size(bounds.size);
                    window.paint_drop_shadows(bounds, corners, &style.shadow);
                }
                window.paint_quad(fill(bounds, style.color).corner_radii(style.radius));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_motion_starts_at_rest_and_ends_exactly_there() {
        for motion in Motion::ALL {
            assert_eq!(motion.progress(Duration::ZERO), Some(0.), "{motion:?}");
            assert_eq!(motion.progress(Duration::from_secs(5)), None);
            // Its last frame is so near that arriving cannot be seen.
            let last = motion.settles() - Duration::from_millis(1);
            let near = motion.progress(last).unwrap();
            assert!((near - 1.).abs() < 0.02, "{motion:?} ends at {near}");
        }
    }

    #[test]
    fn a_change_of_mind_turns_from_where_it_is() {
        let start = Instant::now();
        let later = |ms| start + Duration::from_millis(ms);
        let mut course = Course::resting(0.);
        course.turn(1., Motion::Hover, Duration::ZERO, start);
        let (halfway, arrived) = course.at(later(60));
        assert!(halfway > 0.2 && halfway < 1. && !arrived);
        course.turn(0., Motion::Hover, Duration::ZERO, later(60));
        assert_eq!(course.at(later(60)).0, halfway);
        assert_eq!(course.at(later(2000)), (0., true));
        // Asking for the same target again does not start it over.
        course.turn(1., Motion::Hover, Duration::ZERO, later(3000));
        course.turn(1., Motion::Hover, Duration::ZERO, later(3100));
        assert!(course.at(later(3180)).1);
    }

    #[test]
    fn a_delayed_motion_waits() {
        let start = Instant::now();
        let mut course = Course::resting(0.);
        course.turn(1., Motion::Hover, Duration::from_millis(100), start);
        assert_eq!(course.at(start + Duration::from_millis(90)), (0., false));
        assert!(course.at(start + Duration::from_millis(150)).0 > 0.);
    }

    #[test]
    fn colours_blend_through_the_middle() {
        let grey = Rgba::from(blend(gpui::black(), gpui::white(), 0.5));
        assert!((grey.r - 0.5).abs() < 0.01 && (grey.g - 0.5).abs() < 0.01);
    }
}

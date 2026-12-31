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
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Rgba, Window,
};

use crate::tokens::{Motion, Theme, TAB_OPACITY};
use crate::unfold::Way;

/// One stretch of a [`Course`].
#[derive(Clone, Copy, Debug)]
struct Leg {
    from: f32,
    to: f32,
    /// How fast it was going as it set off, a second.
    speed: f32,
    motion: Motion,
    began: Instant,
}

impl Leg {
    /// Where it is, how fast it goes, and whether it has arrived.
    fn at(&self, now: Instant) -> (f32, f32, bool) {
        let elapsed = now.saturating_duration_since(self.began);
        let off = self.from - self.to;
        if off == 0. && self.speed == 0. {
            return (self.to, 0., true);
        }
        match self.motion.travel(elapsed, off, self.speed) {
            Some((off, speed)) => (self.to + off, speed, false),
            None => (self.to, 0., true),
        }
    }
}

/// A value on its way to `to`, for motion that no single element holds. [`follow`] and the rest
/// keep one for the element with their id.
#[derive(Clone, Copy, Debug)]
pub struct Course {
    leg: Leg,
    /// What it was doing until that began, which it goes on with while it waits.
    before: Leg,
}

impl Course {
    pub fn resting(at: f32) -> Self {
        let leg = Leg {
            from: at,
            to: at,
            speed: 0.,
            motion: Motion::Hover,
            began: Instant::now(),
        };
        Self { leg, before: leg }
    }

    /// Where it is going.
    pub fn to(&self) -> f32 {
        self.leg.to
    }

    fn leg(&self, now: Instant) -> &Leg {
        if now < self.leg.began {
            &self.before
        } else {
            &self.leg
        }
    }

    /// Where it is, and whether it has arrived. A little while back is still known, for what
    /// follows behind it.
    pub fn at(&self, now: Instant) -> (f32, bool) {
        let (at, _, arrived) = self.leg(now).at(now);
        let waits = now < self.leg.began && self.leg.at(self.leg.began) != (self.leg.to, 0., true);
        (at, arrived && !waits)
    }

    /// Whether it is within `near` of where it is going and is not just passing through.
    pub fn rests(&self, now: Instant, near: f32) -> bool {
        // As far as it may still get in a moment.
        const MOMENT: f32 = 0.05;
        let (at, speed, arrived) = self.leg.at(now.max(self.leg.began));
        let there = (at - self.leg.to).abs() < near && speed.abs() * MOMENT < near;
        now >= self.leg.began && (arrived || there)
    }

    /// Turns towards `to` from wherever it is by then and as fast as it is going, so that an
    /// interrupted motion neither jumps nor halts.
    pub fn turn(&mut self, to: f32, motion: Motion, delay: Duration, now: Instant) {
        if self.leg.to != to {
            let (before, began) = (*self.leg(now), now + delay);
            let (from, speed, _) = before.at(began);
            let way = (from - to).abs().max((before.to - to).abs());
            let top = motion.top_speed(way);
            let leg = Leg {
                from,
                to,
                speed: speed.clamp(-top, top),
                motion,
                began,
            };
            *self = Self { leg, before };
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

/// From 0 to 1 the first time this id is drawn, and back to 0 once it is no longer `here`. It comes
/// with the first motion and goes with the second.
pub fn present(
    id: impl Into<ElementId>,
    here: bool,
    (comes, goes): (Motion, Motion),
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let (target, motion) = if here { (1., comes) } else { (0., goes) };
    ease(id.into(), 0., target, (motion, Duration::ZERO), window, cx)
}

/// How far a card of glass has unfolded, and folded again once it is no longer `out`.
pub fn unfold(id: impl Into<ElementId>, out: bool, window: &mut Window, cx: &mut App) -> Way {
    let motions = (Motion::Unfold, Motion::Fold);
    Way(present(id, out, motions, window, cx))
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

    /// Comes in as light under the pointer does.
    pub fn as_light(mut self) -> Self {
        self.motion = Motion::Hover;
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

/// Whether the pointer is over a row, for what the row shows only then.
///
/// Lay [`Pointed::watch`] in the row, which is `relative`, and wrap each such part in
/// [`Pointed::lights`].
#[derive(Clone, Default)]
pub struct Pointed(Rc<Cell<Option<Hitbox>>>);

impl Pointed {
    fn over(&self, window: &Window) -> bool {
        let hitbox = self.0.take();
        let over = hitbox
            .as_ref()
            .is_some_and(|row| under_pointer(row, window));
        self.0.set(hitbox);
        over
    }

    pub fn watch(&self) -> impl IntoElement {
        let (place, row) = (self.0.clone(), self.clone());
        canvas(
            move |bounds, window, _| {
                place.set(Some(window.insert_hitbox(bounds, HitboxBehavior::Normal)));
            },
            move |_, _, window, _| {
                let was = row.over(window);
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                    if phase.capture() {
                        SLIDING.set(false);
                        if row.over(window) != was {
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

    /// `child`, as opaque as the first of these, and as the second under the pointer.
    pub fn lights(
        &self,
        id: impl Into<ElementId>,
        (rests, lit): (f32, f32),
        child: impl IntoElement,
    ) -> impl IntoElement {
        Drawn {
            id: Some((id.into(), "lights").into()),
            how: How::Lights(self.clone(), rests, lit),
            child: child.into_any_element(),
        }
    }
}

/// What has been closed and is still to be seen leaving. The pointer passes through it, and a screen
/// reader hears no more of it.
pub fn passed_by(left: bool, child: impl IntoElement) -> impl IntoElement {
    Drawn {
        id: None,
        how: How::PassedBy(left),
        child: child.into_any_element(),
    }
}

/// What moving glass holds, and none of it that lies past the glass.
pub(crate) fn within(reach: Reach, child: impl IntoElement) -> AnyElement {
    Drawn {
        id: None,
        how: How::Within(reach),
        child: child.into_any_element(),
    }
    .into_any_element()
}

/// A row of a list whose rows are all as tall as it. When its place in the list changes it slides
/// there. One from further off than a list shows comes from its edge.
pub fn placed(id: impl Into<ElementId>, place: usize, row: impl IntoElement) -> impl IntoElement {
    Drawn {
        id: Some((id.into(), "placed").into()),
        how: How::Placed(place),
        child: row.into_any_element(),
    }
}

/// A list whose rows may be of any height. When one comes or goes the others slide to where they lie
/// now, and the one that came lights up in its place.
#[derive(Clone, Default)]
pub struct Rows(Rc<Cell<(Pixels, bool)>>);

impl Rows {
    /// Goes first in the list, among what scrolls, and says where that begins.
    pub fn begin(&self, id: impl Into<ElementId>) -> impl IntoElement {
        let (top, id) = (self.0.clone(), id.into());
        canvas(
            move |bounds, window, cx| {
                // What a list first shows is there already.
                let seen = window.use_keyed_state((id, "seen"), cx, |_, _| false);
                let before = seen.update(cx, |seen, _| std::mem::replace(seen, true));
                top.set((bounds.top(), before));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size(px(0.))
    }

    pub fn row(&self, id: impl Into<ElementId>, row: impl IntoElement) -> impl IntoElement {
        Drawn {
            id: Some((id.into(), "row").into()),
            how: How::Slides(self.clone()),
            child: row.into_any_element(),
        }
    }
}

/// How far words rise into their place, and how long they wait for what was there to begin to go.
const RISES: f32 = 10.;
const TRADES: Duration = Duration::from_millis(90);

/// Something drawn from what it says, which gives its place to the next.
struct Trade<T> {
    here: T,
    shown: Course,
    lift: Course,
    gone: Option<(T, Course, Course)>,
}

/// `what` as `draw` draws it. When it changes the last goes up out of its place and the next rises
/// into it, `wait` later than usual for one that follows another. Changes made quickly turn from
/// where things are.
pub fn trade<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    what: T,
    wait: Duration,
    draw: impl Fn(&T) -> AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let still = cx.global::<Theme>().reduce_motion;
    let held = window.use_keyed_state((id.into(), "trade"), cx, |_, _| Trade {
        here: what.clone(),
        shown: Course::resting(1.),
        lift: Course::resting(0.),
        gone: None,
    });
    let now = Instant::now();
    let (gone, shown, lift, arrived) = held.update(cx, |held, _| {
        if held.here != what {
            held.take(what.clone(), wait, now);
        }
        if still {
            (held.shown, held.lift) = (Course::resting(1.), Course::resting(0.));
            held.gone = None;
        }
        held.gone.take_if(|(_, shown, _)| shown.at(now).1);
        let ((shown, there), (lift, level)) = (held.shown.at(now), held.lift.at(now));
        let gone = held.gone.as_ref();
        let gone = gone.map(|(what, shown, lift)| (draw(what), shown.at(now).0, lift.at(now).0));
        let arrived = there && level && gone.is_none();
        (gone, shown, lift, arrived)
    });
    if !arrived {
        window.request_animation_frame();
    }
    let gone = gone.map(|(words, shown, lift)| {
        div()
            .absolute()
            .top(px(lift))
            .left_0()
            .w_full()
            .opacity(shown.clamp(0., 1.))
            .child(passed_by(true, words))
    });
    div().relative().w_full().children(gone).child(
        div()
            .relative()
            .top(px(lift))
            .opacity(shown.clamp(0., 1.))
            .child(draw(&what)),
    )
}

impl<T> Trade<T> {
    fn take(&mut self, what: T, wait: Duration, now: Instant) {
        let last = std::mem::replace(&mut self.here, what);
        let seen = |course: &Course| course.at(now).0;
        // Words that had hardly come are let go unseen, and those before them go on leaving.
        let before = self.gone.as_ref().map_or(0., |(_, shown, _)| seen(shown));
        if seen(&self.shown) >= before {
            let (mut shown, mut lift) = (self.shown, self.lift);
            shown.turn(0., Motion::Symbol, Duration::ZERO, now);
            lift.turn(-RISES * 0.6, Motion::Symbol, Duration::ZERO, now);
            self.gone = Some((last, shown, lift));
        }
        (self.shown, self.lift) = (Course::resting(0.), Course::resting(RISES));
        self.shown.turn(1., Motion::Settle, TRADES + wait, now);
        self.lift.turn(0., Motion::Settle, TRADES + wait, now);
    }
}

/// The furthest a row is seen to come from, in rows.
const FURTHEST: f32 = 12.;

enum How {
    Lights(Pointed, f32, f32),
    PassedBy(bool),
    Placed(usize),
    Slides(Rows),
    /// Seen only as far as this reaches.
    Within(Reach),
}

/// How far something reaches in its window, asked as it is painted.
pub(crate) type Reach = Rc<dyn Fn(&Window) -> Bounds<Pixels>>;

/// An element drawn in another way than it is laid out, at no cost to the layout.
struct Drawn {
    id: Option<ElementId>,
    how: How,
    child: AnyElement,
}

impl Element for Drawn {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        match &self.how {
            How::PassedBy(true) => window.as_picture(|window| {
                child.prepaint(window, cx);
            }),
            How::Slides(rows) => {
                let (top, _) = rows.0.get();
                let to = f32::from(bounds.top() - top);
                let at = follow("lies", to, Motion::Reorder, window, cx);
                window.with_element_offset(point(px(0.), px(at - to)), |window| {
                    child.prepaint(window, cx);
                });
            }
            How::Placed(place) => {
                let to = *place as f32;
                let at = follow("place", to, Motion::Reorder, window, cx);
                let off = (at - to).clamp(-FURTHEST, FURTHEST);
                window.with_element_offset(point(px(0.), bounds.size.height * off), |window| {
                    child.prepaint(window, cx);
                });
            }
            _ => {
                child.prepaint(window, cx);
            }
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        let (row, rests, lit) = match &self.how {
            How::Lights(row, rests, lit) => (row, rests, lit),
            How::Within(reach) => {
                let mask = gpui::ContentMask {
                    bounds: reach(window),
                };
                return window.with_content_mask(Some(mask), |window| child.paint(window, cx));
            }
            How::PassedBy(true) => return window.as_picture(|window| child.paint(window, cx)),
            How::Slides(rows) => {
                let (_, listed) = rows.0.get();
                let from = if listed { 0. } else { 1. };
                let came = (Motion::Reorder, Duration::ZERO);
                let lit = ease("came".into(), from, 1., came, window, cx).clamp(0., 1.);
                let lit = (lit < 1.).then_some(lit * lit);
                return window.with_element_opacity(lit, |window| child.paint(window, cx));
            }
            _ => return child.paint(window, cx),
        };
        let to = if row.over(window) { *lit } else { *rests };
        let at = follow("lit", to, Motion::Hover, window, cx);
        window.with_element_opacity(Some(at.clamp(0., 1.)), |window| child.paint(window, cx));
    }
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
    use gpui::{Context, Entity, Render, TestAppContext, VisualTestContext};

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

    /// A row of three, one under another, over a page that counts its presses.
    struct Over {
        left: bool,
        order: Vec<usize>,
        pressed: Rc<Cell<(usize, usize)>>,
    }

    impl Render for Over {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (page, card) = (self.pressed.clone(), self.pressed.clone());
            let count = |cell: &Cell<(usize, usize)>, by: (usize, usize)| {
                let (page, card) = cell.get();
                cell.set((page + by.0, card + by.1));
            };
            let rows = self.order.iter().enumerate().map(|(place, name)| {
                let name = *name;
                let row = div()
                    .h(px(20.))
                    .debug_selector(move || format!("row-{name}"));
                placed(("row", name), place, row)
            });
            div()
                .size_full()
                .child(
                    div()
                        .id("page")
                        .absolute()
                        .size_full()
                        .on_click(move |_, _, _| count(&page, (1, 0))),
                )
                .child(div().absolute().top(px(200.)).w(px(50.)).children(rows))
                .child(passed_by(
                    self.left,
                    div()
                        .id("card")
                        .absolute()
                        .size(px(100.))
                        .occlude()
                        .on_click(move |_, _, _| count(&card, (0, 1))),
                ))
        }
    }

    fn over(cx: &mut TestAppContext, still: bool) -> (Entity<Over>, &mut VisualTestContext) {
        cx.update(|cx| {
            let mut theme = Theme::new(false);
            theme.reduce_motion = still;
            cx.set_global(theme);
        });
        cx.add_window_view(|_, _| Over {
            left: false,
            order: vec![0, 1, 2],
            pressed: Default::default(),
        })
    }

    #[gpui::test]
    fn a_press_passes_through_what_has_been_closed(cx: &mut TestAppContext) {
        let (view, cx) = over(cx, true);
        let pressed = view.read_with(cx, |view, _| view.pressed.clone());
        let at = point(px(50.), px(50.));
        cx.simulate_click(at, Default::default());
        assert_eq!(pressed.get(), (0, 1));
        view.update(cx, |view, cx| {
            view.left = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_click(at, Default::default());
        assert_eq!(pressed.get(), (1, 1));
    }

    #[gpui::test]
    fn a_row_that_is_moved_sets_off_from_where_it_was(cx: &mut TestAppContext) {
        for still in [false, true] {
            let (view, cx) = over(cx, still);
            let top = |cx: &mut VisualTestContext| cx.debug_bounds("row-2").unwrap().top();
            assert_eq!(top(cx), px(240.));
            view.update(cx, |view, cx| {
                view.order = vec![2, 0, 1];
                cx.notify();
            });
            cx.run_until_parked();
            if still {
                assert_eq!(top(cx), px(200.));
            } else {
                assert!(top(cx) > px(200.), "it jumped to its new place");
            }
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
        assert!(course.at(later(3250)).1);
    }

    #[test]
    fn whatever_moves_sets_off_from_rest() {
        for motion in Motion::ALL {
            let ahead = motion.progress(motion.settles() / 1000).unwrap();
            assert!(ahead < 0.001, "{motion:?} starts with a jerk: {ahead}");
        }
    }

    #[test]
    fn an_interrupted_spring_keeps_its_speed() {
        let start = Instant::now();
        let later = |us| start + Duration::from_micros(us);
        let speed =
            |course: &Course, us| (course.at(later(us + 100)).0 - course.at(later(us)).0) * 10_000.;
        for (out, back) in [
            (Motion::Unfold, Motion::Fold),
            (Motion::Hover, Motion::Hover),
            (Motion::Gather, Motion::Gather),
        ] {
            for turned in [20_000, 60_000, 110_000] {
                let mut course = Course::resting(0.);
                course.turn(1., out, Duration::ZERO, start);
                let (at, before) = (course.at(later(turned)).0, speed(&course, turned - 100));
                course.turn(0., back, Duration::ZERO, later(turned));
                assert!((course.at(later(turned)).0 - at).abs() < 0.0001);
                let after = speed(&course, turned);
                assert!(
                    (after - before).abs() < 0.25,
                    "{out:?}: {before} to {after}"
                );
                assert_eq!(course.at(later(3_000_000)), (0., true));
            }
        }
    }

    #[test]
    fn a_slow_motion_is_not_thrown_by_a_quick_one() {
        let start = Instant::now();
        let later = |ms| start + Duration::from_millis(ms);
        let mut edge = Course::resting(0.);
        edge.turn(100., Motion::MarkerLeads, Duration::ZERO, start);
        edge.turn(0., Motion::MarkerFollows, Duration::ZERO, later(15));
        let furthest = (15..400).map(|ms| edge.at(later(ms)).0).fold(0., f32::max);
        assert!(furthest < 100., "{furthest}");
    }

    #[test]
    fn what_waits_goes_on_with_what_it_was_doing() {
        let start = Instant::now();
        let later = |ms| start + Duration::from_millis(ms);
        let mut course = Course::resting(0.);
        course.turn(1., Motion::LyricsLine, Duration::ZERO, start);
        let undisturbed = course;
        course.turn(
            3.,
            Motion::LyricsLine,
            Duration::from_millis(50),
            later(100),
        );
        assert_eq!(course.at(later(130)), undisturbed.at(later(130)));
        // What it has already done stays done, for a row that follows a beat behind.
        assert_eq!(course.at(later(60)), undisturbed.at(later(60)));
        assert!(course.at(later(200)).0 > undisturbed.at(later(200)).0);
        assert_eq!(course.at(later(2000)), (3., true));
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

    #[test]
    fn words_trade_places_and_a_quick_change_neither_jumps_nor_leaves_a_ghost() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut held = Trade {
            here: "a",
            shown: Course::resting(1.),
            lift: Course::resting(0.),
            gone: None,
        };
        held.take("b", Duration::ZERO, start);
        let leaving = |held: &Trade<&'static str>, now: Instant| {
            let (what, shown, _) = held.gone.as_ref().unwrap();
            (*what, shown.at(now).0)
        };
        assert_eq!(leaving(&held, start), ("a", 1.));
        assert_eq!(held.shown.at(start).0, 0.);
        // Skipped again before it could be seen: the first goes on leaving from where it is.
        let before = leaving(&held, at(60));
        held.take("c", Duration::ZERO, at(60));
        assert_eq!(leaving(&held, at(60)), before);
        // Once it is there it leaves from there.
        let seen = held.shown.at(at(500)).0;
        assert!(seen > 0.8, "{seen}");
        held.take("d", Duration::ZERO, at(500));
        assert_eq!(leaving(&held, at(500)), ("c", seen));
        assert_eq!(held.shown.at(at(3000)), (1., true));
        assert_eq!(held.lift.at(at(3000)), (0., true));
    }
}

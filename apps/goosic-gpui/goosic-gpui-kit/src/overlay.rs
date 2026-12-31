//! Things that float above the page: [`Popover`], [`Menu`], [`tooltip`] and [`Toast`].
//!
//! Popovers and menus are drawn with GPUI's `deferred(anchored(..))`, which paints them after
//! everything else so nothing can cover them, and snaps them inside the window. They sit on a
//! `Glass::Card` surface (solid under reduced transparency, which `glass_surface` handles).
//! Dismissal is the screen's decision: the component reports a mouse down outside it or Escape
//! through `on_dismiss` and never closes itself, because only the screen owns whether it is open.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    anchored, canvas, deferred, div, point, prelude::*, px, Anchor, AnyView, AnyWindowHandle, App,
    Bounds, Context, Div, ElementId, Entity, FocusHandle, Global, IntoElement, MouseDownEvent,
    Pixels, Point, Render, Role, ScrollHandle, SharedString, Size as GpuiSize, Window, WindowId,
};

use crate::components::{
    draw_glyph, focus_ring, picture, pressed_glyph, text, Artwork, Face, Glyph,
};
use crate::components::{Button, ButtonStyle, OnClick};
use crate::glass::{glass_surface, glass_surface_moving};
use crate::icons::Icon;
use crate::lens::{lines, ring, softened, Lens, Line};
use crate::motion::{follow, hover_fill, unfold};
use crate::origin::{Outline, Source};
use crate::themed::themed;
use crate::tokens::{Glass, Motion, Radius, Size, Space, TextRole, Theme};
use crate::unfold::{begins, morphed, Way};

/// What a menu item or a dismissal does.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Space kept between an overlay and the window's edge.
const WINDOW_MARGIN: Pixels = px(8.);

/// How far what a card holds trails the glass as that opens.
const TRAILS: Pixels = px(10.);

/// How much of what is seen through the glass is covered under sentences.
const TO_READ: f32 = 0.8;

/// The glass of a card that is on its `way` out of `from`, or out of `point` without one.
fn card_glass(
    from: Option<Source>,
    point: Point<Pixels>,
    way: Way,
    theme: &Theme,
) -> gpui::AnyElement {
    way_glass(way, move |rest| begins(from.as_ref(), point, rest), theme)
}

/// The glass of a card that is on its `way` from the shape `first` says, given where it rests.
fn way_glass(
    way: Way,
    first: impl Fn(Bounds<Pixels>) -> Outline + 'static,
    theme: &Theme,
) -> gpui::AnyElement {
    if way.still() {
        return glass_surface(Glass::Card, theme);
    }
    glass_surface_moving(Glass::Card, theme, move |rest, radius, window| {
        way.glass(rest, radius, first(rest), whole(window))
    })
}

/// What can be seen is cut square, and glass on its way is far rounder than the card it becomes: the
/// largest part of `glass` whose own corners lie on corners rounded by `radius`.
fn inside_corners(glass: Bounds<Pixels>, radius: Pixels) -> Bounds<Pixels> {
    glass.inset(radius.max(px(0.)) * (1. - std::f32::consts::FRAC_1_SQRT_2))
}

/// A card that opens over the page and closes again: a dialog, Quick Search. Its glass grows out of
/// where it was asked for and shrinks back there, and is never faded, as a menu's is not.
#[derive(Clone)]
pub struct Opening {
    way: Way,
    from: Option<Source>,
    at: Point<Pixels>,
    leaving: bool,
    /// How far the card trails its glass.
    trails: Pixels,
    card: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Opening {
    /// How far the card with this id is, which is on its way out once it is no longer `here`. It
    /// comes from `from`, wherever that is, or else from the point of the card nearest to `at`.
    pub fn new(
        id: impl Into<ElementId>,
        here: bool,
        (from, at): (Option<Point<Pixels>>, Point<Pixels>),
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let spot = |at| Source::from((Bounds::centered_at(at, gpui::size(px(1.), px(1.))), px(0.)));
        Self {
            way: unfold(id, here, window, cx),
            from: from.map(spot),
            at,
            leaving: !here,
            trails: px(0.),
            card: Rc::default(),
        }
    }

    /// The card trails its glass a little, which [`Opening::held`] sees to.
    pub fn trailing(mut self) -> Self {
        self.trails = TRAILS * (self.way.0 - 1.);
        self
    }

    /// Whether it lies in its place.
    pub fn still(&self) -> bool {
        self.way.still()
    }

    /// The part of the way it has come, from 0 to 1.
    pub fn part(&self) -> f32 {
        self.way.part()
    }

    /// Whether it has closed and nothing of it is left to see.
    pub fn is_over(&self) -> bool {
        self.leaving && self.way.is_back(self.from.as_ref())
    }

    /// How the card itself is drawn: it lies where it rests, and what it holds comes up as the glass
    /// grows round it.
    pub fn held<E: Styled>(&self, card: E) -> E {
        card.top(self.trails).opacity(self.part().powi(3))
    }

    /// The first child of the card, in place of its glass. At rest it is that glass.
    pub fn surface(&self, theme: &Theme) -> gpui::AnyElement {
        if self.way.still() {
            return glass_surface(Glass::Card, theme);
        }
        self.mark()
    }

    /// [`Opening::surface`] for a card with sentences to read. What lies under glass is still seen
    /// through it, and small grey words are lost over a strong cover, so most of it is covered.
    pub fn surface_to_read(&self, theme: &Theme) -> gpui::AnyElement {
        let solid = theme.reduce_transparency || theme.performance;
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.surface(theme))
            .children((!solid).then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(Radius::POPOVER)
                    .bg(theme.colors.glass_solid.opacity(TO_READ))
            }))
            .into_any_element()
    }

    /// The glass as the first child of something that is itself neither faded nor moved.
    pub fn under(&self, theme: &Theme) -> gpui::AnyElement {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(card_glass(self.from.clone(), self.at, self.way, theme))
            .child(self.mark())
            .into_any_element()
    }

    /// Marks its parent as the card, for one that has a surface of its own.
    pub fn mark(&self) -> gpui::AnyElement {
        let card = self.card.clone();
        canvas(move |bounds, _, _| card.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element()
    }

    /// Where the glass is, as it is painted.
    fn outline(&self, radius: Pixels, window: &Window) -> Outline {
        let Some(mut rest) = self.card.get() else {
            return (Bounds::default(), px(0.));
        };
        rest.origin.y -= self.trails;
        let first = begins(self.from.as_ref(), self.at, rest);
        self.way.glass(rest, radius, first, whole(window))
    }

    /// The card, or what it holds, of which nothing is seen past the glass while that moves.
    pub fn within(&self, child: impl IntoElement) -> gpui::AnyElement {
        if self.way.still() {
            return child.into_any_element();
        }
        let opens = self.clone();
        let reach = move |window: &Window| {
            let (glass, radius) = opens.outline(Radius::POPOVER, window);
            inside_corners(glass, radius - Radius::POPOVER)
        };
        crate::motion::within(Rc::new(reach), child)
    }

    /// The glass while it moves, which is laid under the card, beside it: what the card holds is
    /// faded, and the glass must not be. One that is `raised` has the shadow a card of its own casts.
    pub fn glass(&self, raised: bool, theme: &Theme) -> Option<gpui::AnyElement> {
        if self.way.still() || self.is_over() {
            return None;
        }
        let opens = self.clone();
        let glass = glass_surface_moving(Glass::Card, theme, move |_, radius, window| {
            opens.outline(radius, window)
        });
        let opens = self.clone();
        let shadow = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let (place, radius) = opens.outline(Radius::POPOVER, window);
                // As `shadow_2xl` is, which it has at rest.
                let shadow = gpui::BoxShadow {
                    color: gpui::black().opacity(0.25 * opens.part().powi(3)),
                    offset: point(px(0.), px(25.)),
                    blur_radius: px(50.),
                    spread_radius: px(-12.),
                    inset: false,
                };
                window.paint_drop_shadows(place, radius.into(), &[shadow]);
            },
        );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(raised.then_some(shadow))
                .child(glass)
                .into_any_element(),
        )
    }
}

/// As much of the window as moving glass keeps to.
fn whole(window: &Window) -> Bounds<Pixels> {
    Bounds::new(point(px(0.), px(0.)), window.viewport_size()).inset(px(2.))
}

// ── Placement ───────────────────────────────────────────────────────────────────────────────

/// Where a context menu opens: at the pointer.
pub fn context_menu_position(event: &MouseDownEvent) -> Point<Pixels> {
    event.position
}

/// The top-left corner that keeps a box of `size` anchored at `anchor` inside a window of
/// `window_size`, `margin` from every edge. A box too large for the window pins to the margin.
pub fn clamp_to_window(
    anchor: Point<Pixels>,
    size: GpuiSize<Pixels>,
    window_size: GpuiSize<Pixels>,
    margin: Pixels,
) -> Point<Pixels> {
    let axis = |anchor: f32, size: f32, window: f32, margin: f32| {
        let max = window - size - margin;
        anchor.min(max).max(margin)
    };
    point(
        px(axis(
            f32::from(anchor.x),
            f32::from(size.width),
            f32::from(window_size.width),
            f32::from(margin),
        )),
        px(axis(
            f32::from(anchor.y),
            f32::from(size.height),
            f32::from(window_size.height),
            f32::from(margin),
        )),
    )
}

/// The next enabled index when moving `delta` (1 or -1) from `current`, wrapping around. With
/// nothing highlighted, Down finds the first enabled row and Up the last.
pub fn step_highlight(enabled: &[bool], current: Option<usize>, delta: i32) -> Option<usize> {
    let count = enabled.len() as i32;
    if count == 0 || !enabled.iter().any(|e| *e) {
        return None;
    }
    let mut index = match current {
        Some(c) => c as i32,
        None if delta > 0 => -1,
        None => count,
    };
    for _ in 0..count {
        index = (index + delta).rem_euclid(count);
        if enabled[index as usize] {
            return Some(index as usize);
        }
    }
    None
}

/// Retain only unambiguous keyboard identities. Separators are omitted by the caller.
fn unique_item_keys(ids: &[ElementId]) -> Vec<Option<ElementId>> {
    let mut seen = HashSet::new();
    let mut duplicates = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            duplicates.insert(id);
        }
    }
    ids.iter()
        .map(|id| (!duplicates.contains(&id)).then(|| id.clone()))
        .collect()
}

// ── Shared state: focus and highlight ───────────────────────────────────────────────────────

struct OverlayState {
    focus: FocusHandle,
    focused: bool,
    highlight: Option<ElementId>,
    highlighted_child: Option<usize>,
}

fn overlay_state(
    id: &ElementId,
    focus: Option<FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<OverlayState> {
    let state = window.use_keyed_state((id.clone(), "overlay"), cx, |_, cx| OverlayState {
        focus: focus.unwrap_or_else(|| cx.focus_handle()),
        focused: false,
        highlight: None,
        highlighted_child: None,
    });
    // Take keyboard focus once when the overlay appears, so Escape and the arrows reach it.
    let needs_focus = !state.read(cx).focused;
    if needs_focus {
        let focus = state.read(cx).focus.clone();
        state.update(cx, |s, _| s.focused = true);
        focus.focus(window, cx);
    }
    state
}

// ── Popover ─────────────────────────────────────────────────────────────────────────────────

/// Content on a card of glass, floating at a point.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    label: SharedString,
    anchor: Point<Pixels>,
    from: Option<Source>,
    leaving: bool,
    children: Vec<gpui::AnyElement>,
    on_dismiss: Option<Callback>,
}

impl Popover {
    /// `label` is what a screen reader calls the dialog.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            anchor: point(px(0.), px(0.)),
            from: None,
            leaving: false,
            children: Vec::new(),
            on_dismiss: None,
        }
    }

    /// The window position of its top-left corner; it snaps inside the window.
    pub fn anchor(mut self, anchor: Point<Pixels>) -> Self {
        self.anchor = anchor;
        self
    }

    /// What its glass opens out of: the button that was pressed.
    pub fn opens_from(mut self, from: impl Into<Source>) -> Self {
        self.from = Some(from.into());
        self
    }

    /// It has been closed and folds away. It is only a picture by then, and takes nothing.
    pub fn leaving(mut self, leaving: bool) -> Self {
        self.leaving = leaving;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// Called on a mouse down outside the popover and on Escape.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let leaving = self.leaving;
        let way = unfold((self.id.clone(), "shown"), !leaving, window, cx);
        if leaving && way.is_back(self.from.as_ref()) {
            return div().into_any_element();
        }
        let opens = Opening {
            way,
            from: self.from,
            at: self.anchor,
            leaving,
            trails: px(0.),
            card: Rc::default(),
        };
        let surface = div()
            .relative()
            .rounded(Radius::POPOVER)
            .p(Space::M)
            .child(opens.under(&theme))
            .child(
                opens.within(
                    div()
                        .relative()
                        .top(TRAILS * (way.0 - 1.))
                        .opacity(opens.part().powi(3))
                        .children(self.children),
                ),
            );
        let surface = if leaving {
            surface.into_any_element()
        } else {
            let focus = overlay_state(&self.id, None, window, cx)
                .read(cx)
                .focus
                .clone();
            let dismiss_out = self.on_dismiss.clone();
            let dismiss_key = self.on_dismiss;
            surface
                .id(self.id)
                .role(Role::Dialog)
                .aria_label(self.label)
                .track_focus(&focus)
                .on_mouse_down_out(move |_, window, cx| {
                    if let Some(dismiss) = &dismiss_out {
                        dismiss(window, cx);
                    }
                })
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        if let Some(dismiss) = &dismiss_key {
                            dismiss(window, cx);
                            // One Escape closes one thing: what is under this hears it no more.
                            cx.stop_propagation();
                        }
                    }
                })
                .into_any_element()
        };
        deferred(themed(
            theme.clone(),
            anchored()
                .position(self.anchor)
                .snap_to_window_with_margin(WINDOW_MARGIN)
                .child(surface),
        ))
        .priority(1)
        .into_any_element()
    }
}

// ── Menu ────────────────────────────────────────────────────────────────────────────────────

#[derive(Clone)]
enum MenuEntry {
    Item(MenuItem),
    Separator,
}

/// One row of a [`Menu`], or [`MenuItem::separator`].
#[derive(Clone)]
pub struct MenuItem {
    id: ElementId,
    label: SharedString,
    icon: Option<Glyph>,
    face: Option<Face>,
    detail: SharedString,
    checked: bool,
    shortcut: Option<SharedString>,
    disabled: bool,
    destructive: bool,
    on_click: Option<Callback>,
    separator: bool,
}

impl MenuItem {
    /// How large a [`MenuItem::picture`] is drawn, for the size to ask for.
    pub const PICTURE: Pixels = MENU_FACE;

    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            face: None,
            detail: SharedString::default(),
            checked: false,
            shortcut: None,
            disabled: false,
            destructive: false,
            on_click: None,
            separator: false,
        }
    }

    /// A line between groups of items: `menu.item(MenuItem::separator())`.
    pub fn separator() -> Self {
        let mut item = Self::new("separator", "");
        item.separator = true;
        item
    }

    /// Drawn before the label; every item has one, or a menu reads as ragged.
    pub fn icon(mut self, icon: impl Into<Glyph>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Someone's round picture in the icon's place, or the initial of the label while there is none.
    pub fn picture(mut self, picture: Artwork) -> Self {
        self.face = Some(Face::Picture(picture));
        self
    }

    /// An icon in a circle as large as a picture, for a row that stands beside people's.
    pub fn round_icon(mut self, icon: impl Into<Glyph>) -> Self {
        self.icon = None;
        self.face = Some(Face::Icon(icon.into()));
        self
    }

    /// A second line under the label of a row that has a picture.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = detail.into();
        self
    }

    fn height(&self) -> Pixels {
        if self.face.is_some() {
            MENU_FACE_ROW
        } else {
            MENU_ROW
        }
    }

    /// Marks the one in use with a tick at the trailing edge.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// The shortcut as text, shown at the trailing edge and announced to screen readers.
    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draws the label in the warning colour: Delete, Remove, Sign out.
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// A list of actions on a popover. A "More" button and a right-click both open one.
#[derive(Clone, IntoElement)]
pub struct Menu {
    id: ElementId,
    label: SharedString,
    anchor: Point<Pixels>,
    from: Option<Source>,
    above: bool,
    entries: Vec<MenuEntry>,
    focus: Option<FocusHandle>,
    on_dismiss: Option<Callback>,
    /// The window it belongs to, when it has one of its own, and the room it leaves round itself.
    apart: Option<(AnyWindowHandle, Pixels)>,
    /// Whether that window is the menu's surface, and the menu draws none.
    bare: bool,
    leaving: bool,
    gone: bool,
}

/// How high a row of a menu is, and a line between two groups with the space round it.
const MENU_ROW: Pixels = px(32.);
/// The column its icons share.
const MENU_ICON: Pixels = px(20.);
/// How large a person's picture is, and the row it is in. With one, every row's column is as wide.
const MENU_FACE: Pixels = px(32.);
const MENU_FACE_ROW: Pixels = px(46.);
const MENU_FACES_NARROWEST: Pixels = px(270.);
const MENU_TICK: Pixels = px(14.);
const MENU_LINE: Pixels = px(1.);
const MENU_NARROWEST: Pixels = px(200.);
const MENU_ROW_WIDEST: Pixels = px(320.);

/// How deep a menu's edge still bends what is near it as it lands.
const MENU_RIM: f32 = 6.;

/// How wide `words` are, set in one line.
fn line_width(words: &SharedString, role: TextRole, window: &Window, theme: &Theme) -> Pixels {
    let style = theme.text(role);
    let mut font = gpui::font(crate::tokens::ui_font());
    font.weight = style.weight;
    let run = gpui::TextRun {
        len: words.len(),
        font,
        color: style.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(words.clone(), style.size, &[run], None);
    line.width().ceil()
}

/// Has `act` done in `owner`, once the window that asks has been put back.
fn elsewhere(act: Callback, owner: AnyWindowHandle) -> Callback {
    Rc::new(move |_, cx| {
        let act = act.clone();
        cx.defer(move |cx| {
            let _ = owner.update(cx, |_, window, cx| act(window, cx));
        })
    })
}

impl Menu {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            anchor: point(px(0.), px(0.)),
            from: None,
            above: false,
            entries: Vec::new(),
            focus: None,
            on_dismiss: None,
            apart: None,
            bare: false,
            leaving: false,
            gone: false,
        }
    }

    /// Draws it over all of a window made for it, except for a `margin` round it where its shadow
    /// falls. What it does is still done in `owner`, the window it was opened from.
    pub fn apart(mut self, owner: AnyWindowHandle, margin: Pixels) -> Self {
        self.apart = Some((owner, margin));
        self
    }

    /// How large it is where nothing holds it back.
    pub fn size(&self, window: &Window, theme: &Theme) -> GpuiSize<Pixels> {
        let measure = |words: &SharedString, role: TextRole| line_width(words, role, window, theme);
        let (mut width, mut height) = (px(0.), Space::XS * 2.);
        for entry in &self.entries {
            match entry {
                MenuEntry::Separator => height += MENU_LINE + Space::XS * 2.,
                MenuEntry::Item(item) => {
                    height += item.height();
                    let shortcut = item.shortcut.as_ref().map_or(px(0.), |shortcut| {
                        Space::S + measure(shortcut, TextRole::Secondary)
                    });
                    let tick = if item.checked {
                        Space::S + MENU_TICK
                    } else {
                        px(0.)
                    };
                    let words = measure(&item.label, TextRole::Body)
                        .max(measure(&item.detail, TextRole::Secondary));
                    // The last point keeps rounding from cutting a name short.
                    width =
                        width.max(self.column() + Space::S * 3. + words + shortcut + tick + px(1.));
                }
            }
        }
        let width = width.min(MENU_ROW_WIDEST) + Space::XS * 2.;
        gpui::size(width.max(self.narrowest()), height)
    }

    /// What the `glass` carries on its way: the picture that was pressed, dissolving, and what the rows
    /// hold coming up in its place, small and soft at first. All of it is as far along as the glass.
    fn carried(
        &self,
        rest: Bounds<Pixels>,
        glass: Outline,
        (way, freed): (Way, f32),
        scrolled: Pixels,
        theme: &Theme,
        window: &Window,
    ) -> gpui::AnyElement {
        let (shape, radius) = glass;
        let (wide, high) = (f32::from(shape.size.width), f32::from(shape.size.height));
        let part = way.part();
        let lens = Lens {
            width: wide,
            height: high,
            radius: f32::from(radius),
            // As a picture of the menu would be, so that none of it is ever past the glass.
            scale: (shape.size.width / rest.size.width).min(shape.size.height / rest.size.height),
            blur: 3.5 * (1. - part),
            alpha: part * part,
            // Its rows lie near the edge, and must not be bent once it lands.
            rim: MENU_RIM,
        };
        let pressed = self.from.as_ref().and_then(|from| from.picture.clone());
        let pressed = pressed.map(|art| {
            div()
                .absolute()
                .top_0()
                .left_0()
                // It is gone by the time the rows can be read.
                .opacity((1. - part).powi(5) * (1. - freed))
                .child(picture(
                    art,
                    (shape.size.width, shape.size.height),
                    radius,
                    theme,
                ))
        });
        let place = div()
            .absolute()
            .left(shape.left() - rest.left())
            .top(shape.top() - rest.top())
            .w(shape.size.width)
            .h(shape.size.height);
        let whole = rest.size;
        let of_menu = |x: Pixels, y: Pixels| {
            point(
                f32::from(x - whole.width / 2.),
                f32::from(y - whole.height / 2.),
            )
        };
        let at = |middle: Point<f32>, side: Pixels| {
            div()
                .absolute()
                .left(px(wide / 2. + middle.x) - side / 2.)
                .top(px(high / 2. + middle.y) - side / 2.)
                .size(side)
        };
        // A symbol, softened as the words are.
        let symbol = |glyph: Glyph, middle: Point<f32>, side: Pixels, strength: f32| {
            let seen = lens.see(middle, f32::from(side) / 2.);
            let scale = seen.shape[0][0];
            let color = theme.colors.text_primary;
            let Glyph::Icon(icon) = glyph else {
                let side = side * scale;
                let drawn = at(seen.at, side).opacity(seen.alpha * strength);
                return vec![drawn.child(draw_glyph(glyph, side, color))];
            };
            let copies = (lens.blur >= 0.15).then(|| ring(lens.blur * 0.75));
            let each = softened(seen.alpha, lens.blur) * strength;
            std::iter::once((0., 0.))
                .chain(copies.into_iter().flatten())
                .map(|(x, y)| {
                    at(seen.at + point(x, y), side)
                        .child(pressed_glyph(icon, side, color, scale, each))
                })
                .collect()
        };
        let (column, edge) = (self.column(), Space::XS + Space::S);
        let mut words = Vec::new();
        let mut held = Vec::new();
        let mut top = Space::XS + scrolled;
        for entry in &self.entries {
            let item = match entry {
                MenuEntry::Separator => {
                    let middle = of_menu(whole.width / 2., top + Space::XS + MENU_LINE / 2.);
                    top += MENU_LINE + Space::XS * 2.;
                    let seen = lens.see(middle, 2.);
                    // It is never longer than the glass is wide there.
                    let long = (whole.width - edge * 2.) * lens.scale;
                    let long = long.min(px((wide - 2. * f32::from(edge)).max(0.)));
                    held.push(
                        div()
                            .absolute()
                            .left((shape.size.width - long) / 2.)
                            .top(px(high / 2. + seen.at.y) - MENU_LINE / 2.)
                            .w(long)
                            .h(MENU_LINE)
                            .opacity(seen.alpha)
                            .bg(theme.colors.hairline),
                    );
                    continue;
                }
                MenuEntry::Item(item) => item,
            };
            let middle = top + item.height() / 2.;
            top += item.height();
            // What a long menu has scrolled out of sight.
            if middle < Space::XS || middle > whole.height - Space::XS {
                continue;
            }
            let strength = if item.disabled { 0.4 } else { 1. };
            let lead = of_menu(edge + column / 2., middle);
            if let Some(icon) = &item.icon {
                held.extend(symbol(icon.clone(), lead, px(16.), strength));
            }
            if let Some(face) = &item.face {
                let seen = lens.see(lead, f32::from(MENU_FACE) / 2.);
                let side = MENU_FACE * seen.shape[0][0];
                let drawn = at(seen.at, side).opacity(seen.alpha * strength);
                held.push(drawn.child(face.clone().draw(&item.label, side, theme)));
            }
            let mut end = whole.width - edge;
            if item.checked {
                let tick = of_menu(end - MENU_TICK / 2., middle);
                held.extend(symbol(Icon::Check.into(), tick, MENU_TICK, strength));
                end -= MENU_TICK + Space::S;
            }
            let mut line = |role: TextRole, words_: &SharedString, x: Pixels, y: Pixels, room| {
                let mut style = theme.text(role);
                if role == TextRole::Body {
                    style.color = theme.colors.text_primary;
                }
                style.color = style.color.opacity(strength);
                words.push(Line {
                    words: words_.clone(),
                    style,
                    at: of_menu(x, y),
                    room,
                });
            };
            let high = |role: TextRole| theme.text(role).line_height;
            if let Some(shortcut) = &item.shortcut {
                let role = TextRole::Secondary;
                let long = line_width(shortcut, role, window, theme);
                line(
                    role,
                    shortcut,
                    end - long,
                    middle - high(role) / 2.,
                    long + px(1.),
                );
                end -= long + Space::S;
            }
            let start = edge + column + Space::S;
            let (title, detail) = (high(TextRole::Body), high(TextRole::Secondary));
            let both = if item.detail.is_empty() {
                title
            } else {
                title + detail
            };
            let first = middle - both / 2.;
            line(TextRole::Body, &item.label, start, first, end - start);
            if !item.detail.is_empty() {
                line(
                    TextRole::Secondary,
                    &item.detail,
                    start,
                    first + title,
                    end - start,
                );
            }
        }
        place
            .children(pressed)
            .children(held)
            .child(lines(lens, words))
            .into_any_element()
    }

    /// The room left round it: in a window of its own, for its shadow.
    fn room(&self) -> Pixels {
        self.apart
            .map_or(WINDOW_MARGIN + Space::XS, |(_, margin)| margin)
    }

    /// Where it rests in its window.
    fn rests(&self, window: &Window, theme: &Theme) -> Bounds<Pixels> {
        let whole = window.viewport_size();
        if let Some((_, margin)) = self.apart {
            return Bounds::new(point(px(0.), px(0.)), whole).inset(margin);
        }
        let mut size = self.size(window, theme);
        size.height = size.height.min(whole.height - self.room() * 2.);
        let mut corner = self.anchor;
        if self.above {
            corner.y -= size.height;
        }
        Bounds::new(clamp_to_window(corner, size, whole, WINDOW_MARGIN), size)
    }

    fn faces(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry, MenuEntry::Item(item) if item.face.is_some()))
    }

    /// How wide the space before the labels is, so that they all start on one line.
    fn column(&self) -> Pixels {
        if self.faces() {
            MENU_FACE
        } else {
            MENU_ICON
        }
    }

    fn narrowest(&self) -> Pixels {
        if self.faces() {
            MENU_FACES_NARROWEST
        } else {
            MENU_NARROWEST
        }
    }

    /// The window it has to itself is its surface: it draws none, and stays where it is as it
    /// fades in.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn anchor(mut self, anchor: Point<Pixels>) -> Self {
        self.anchor = anchor;
        self
    }

    /// What its glass comes out of and goes back into: the artwork or the button that opened it.
    /// Without it, that is a drop at the anchor.
    pub fn opens_from(mut self, from: Option<Source>) -> Self {
        self.from = from;
        self
    }

    /// Whether what it came out of is still there to fold back into, wherever that is by now.
    pub fn finds_its_way(&mut self) -> bool {
        let Some(from) = &self.from else { return true };
        let now = from.now().map(|now| now.outline);
        if let (Some(from), Some(outline)) = (&mut self.from, now) {
            from.outline = outline;
        }
        now.is_some()
    }

    /// It has been closed and folds away: the same rows, which do nothing any more.
    pub fn leaving(mut self) -> Self {
        self.leaving = true;
        self.on_dismiss = None;
        for entry in &mut self.entries {
            if let MenuEntry::Item(item) = entry {
                item.on_click = None;
            }
        }
        self
    }

    /// What it came out of is not there any more, as after a choice that opened another page. It folds
    /// into a drop at its anchor, and lets go of the picture on the way there.
    pub fn gone(mut self, gone: bool) -> Self {
        self.gone = gone;
        self
    }

    /// Opens upwards: the anchor is the menu's lower corner, for a button near the window's foot.
    pub fn above(mut self) -> Self {
        self.above = true;
        self
    }

    /// The handle the menu takes the keyboard with, for an owner that asks who has it.
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(if item.separator {
            MenuEntry::Separator
        } else {
            MenuEntry::Item(item)
        });
        self
    }

    /// Called on a mouse down outside, on Escape, and after any item runs.
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Menu {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (column, narrowest) = (self.column(), self.narrowest());
        let leaving = self.leaving;
        let way = unfold((self.id.clone(), "shown"), !leaving, window, cx);
        let freed = if leaving {
            let to = if self.gone { 1. } else { 0. };
            follow((self.id.clone(), "freed"), to, Motion::Fold, window, cx)
        } else {
            0.
        };
        let back = match self.gone {
            true => freed > 0.98 && way.is_back(None),
            false => way.is_back(self.from.as_ref()),
        };
        // Once it has folded it is over, though the page it came from may leave only now.
        let over = window.use_keyed_state((self.id.clone(), "over"), cx, |_, _| false);
        let done = leaving && (back || *over.read(cx));
        if *over.read(cx) != done {
            over.update(cx, |over, _| *over = done);
        }
        if done {
            return div().into_any_element();
        }
        let rest = self.rests(window, &theme);
        let point = match (self.apart, self.above) {
            (None, _) => self.anchor,
            (_, true) => rest.bottom_left(),
            _ => rest.origin,
        };
        let bare = self.bare;
        // A window's own surface does not move, and what is in it only fades in.
        let still = bare || way.still();
        let scrolled = window
            .use_keyed_state((self.id.clone(), "scrolled"), cx, |_, _| {
                ScrollHandle::new()
            })
            .read(cx)
            .clone();
        // The rows are there from the first frame, for the pointer and the keyboard. Until the glass
        // is still it draws what they hold, and moves it.
        let from = self.from.clone();
        let first = move |rest| {
            let first = begins(from.as_ref(), point, rest);
            match freed > 0. {
                true => morphed(first, begins(None, point, rest), freed),
                false => first,
            }
        };
        let held = (!still).then(|| {
            let (glass, radius) = way.glass(rest, Radius::POPOVER, first(rest), whole(window));
            self.carried(
                rest,
                (glass, radius),
                (way, freed),
                scrolled.offset().y,
                &theme,
                window,
            )
        });
        let ink = if still { 1. } else { 0. };
        // The fill under a row is where the row rests, past the glass until that has landed.
        let fills = match bare {
            true => way.part(),
            false => way.part().powi(6),
        };
        let state = overlay_state(&self.id, self.focus.take(), window, cx);
        let focus = state.read(cx).focus.clone();
        if let Some((owner, _)) = self.apart {
            for entry in &mut self.entries {
                if let MenuEntry::Item(item) = entry {
                    item.on_click = item.on_click.take().map(|act| elsewhere(act, owner));
                }
            }
            self.on_dismiss = self.on_dismiss.map(|act| elsewhere(act, owner));
        }
        let dismiss = self.on_dismiss.take();
        let room = self.room();

        // What each enabled-or-not row does, by row index among items, for the keyboard.
        let mut enabled = Vec::new();
        let mut actions: Vec<Option<Callback>> = Vec::new();
        let mut row_locations = Vec::new();
        let mut ids = Vec::new();
        let size_of_set = self
            .entries
            .iter()
            .filter(|e| matches!(e, MenuEntry::Item(_)))
            .count();
        for (child_index, entry) in self.entries.iter().enumerate() {
            if let MenuEntry::Item(item) = entry {
                row_locations.push(child_index);
                ids.push(item.id.clone());
                enabled.push(!item.disabled);
                // The retained keyboard index can refer to a row that became disabled
                // between frames. Such rows must never carry an executable key action.
                actions.push(if item.disabled {
                    None
                } else {
                    item.on_click.clone()
                });
            }
        }

        let keys = unique_item_keys(&ids);
        for (index, key) in keys.iter().enumerate() {
            if key.is_none() {
                enabled[index] = false;
                actions[index] = None;
            }
        }
        let highlight_index = state.update(cx, |state, _| {
            let index = state
                .highlight
                .as_ref()
                .and_then(|id| keys.iter().position(|key| key.as_ref() == Some(id)));
            if index.is_none() {
                state.highlight = None;
            }
            let child = index.map(|index| row_locations[index]);
            if state.highlighted_child != child {
                if let Some(child) = child {
                    scrolled.scroll_to_item(child);
                }
                state.highlighted_child = child;
            }
            index
        });

        let mut rows = Vec::new();
        let mut index = 0usize;
        for entry in self.entries {
            let item = match entry {
                MenuEntry::Separator => {
                    rows.push(
                        div()
                            .opacity(if bare { fills } else { ink })
                            .h(MENU_LINE)
                            .my(Space::XS)
                            .mx(Space::S)
                            .bg(theme.colors.hairline)
                            .into_any_element(),
                    );
                    continue;
                }
                MenuEntry::Item(item) => item,
            };
            let position = index;
            index += 1;
            // No control turns red (Palette.xaml): a destructive item is marked by its wording and its
            // place at the end of the menu, and keeps the neutral primary colour.
            let fg = theme.colors.text_primary;
            // Preserve the old index for stepping past a newly unavailable row,
            // but don't depict or report that disabled row as the active action.
            let highlighted = !item.disabled && highlight_index == Some(position);
            let row_id = item.id.clone();
            let height = item.height();
            let mut row = div()
                .id(item.id)
                .relative()
                .when(!leaving, |row| row.role(Role::MenuItem))
                .aria_label(item.label.clone())
                .aria_position_in_set(position + 1)
                .aria_size_of_set(size_of_set)
                .when(item.checked, |row| row.aria_selected(true))
                .flex()
                .items_center()
                .gap(Space::S)
                .h(height)
                .px(Space::S)
                .rounded(Radius::ROW)
                .when(item.checked, |row| row.bg(theme.colors.fill))
                .when(highlighted, |row| row.bg(theme.colors.fill_hover));
            if !item.detail.is_empty() {
                row = row.aria_description(item.detail.clone());
            }
            if let Some(shortcut) = &item.shortcut {
                row = row.aria_keyshortcuts(shortcut.clone());
            }
            if highlighted {
                // The highlight is the menu's keyboard focus: the fill says where it is, and the
                // ring (shared with every other control) says it is the keyboard's.
                row = row
                    .aria_active_descendant()
                    .child(focus_ring(&theme, Radius::ROW));
            }
            if !item.disabled {
                row = row.child(hover_fill(&row_id, Radius::ROW, theme.colors.fill_hover));
            }
            let name = item.label.clone();
            row = row
                .child(
                    div()
                        .w(column)
                        .opacity(ink)
                        .flex()
                        .justify_center()
                        .flex_none()
                        .text_color(fg)
                        .children(item.icon.map(|icon| draw_glyph(icon, px(16.), fg)))
                        .children(item.face.map(|face| {
                            let kind = match face {
                                Face::Picture(Artwork::Empty) => "initial",
                                Face::Picture(_) => "picture",
                                Face::Icon(_) => "icon",
                            };
                            let name = item.label.clone();
                            div()
                                .debug_selector(move || format!("{kind}-{name}"))
                                .child(face.draw(&item.label, MENU_FACE, &theme))
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .opacity(ink)
                        .child(
                            text(TextRole::Body, &theme)
                                .truncate()
                                .text_color(fg)
                                .child(item.label),
                        )
                        .when(!item.detail.is_empty(), |lines| {
                            lines.child(
                                text(TextRole::Secondary, &theme)
                                    .truncate()
                                    .child(item.detail),
                            )
                        }),
                )
                .children(item.shortcut.map(|shortcut| {
                    text(TextRole::Secondary, &theme)
                        .opacity(ink)
                        .child(shortcut)
                }))
                .when(item.checked, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .opacity(ink)
                            .debug_selector(move || format!("checked-{name}"))
                            .child(draw_glyph(Icon::Check.into(), MENU_TICK, fg)),
                    )
                });
            row = if item.disabled {
                row.aria_disabled(true)
                    .aria_description("Unavailable")
                    .opacity(0.4)
            } else {
                let action = item.on_click;
                let dismiss = dismiss.clone();
                row.cursor_pointer().on_click(move |_, window, cx| {
                    if let Some(action) = &action {
                        action(window, cx);
                    }
                    if let Some(dismiss) = &dismiss {
                        dismiss(window, cx);
                    }
                })
            };
            rows.push(
                div()
                    .flex_none()
                    .opacity(fills)
                    .child(row)
                    .into_any_element(),
            );
        }

        let dismiss_out = dismiss.clone();
        let list = div()
            .id(self.id)
            .when(!leaving, |list| {
                list.role(Role::Menu)
                    .aria_label(self.label)
                    .track_focus(&focus)
                    .occlude()
            })
            .relative()
            .flex()
            .flex_col()
            .min_w(narrowest)
            .map(|list| match self.apart {
                Some(_) => list.w_full(),
                None => list.w(rest.size.width),
            })
            .p(Space::XS)
            .rounded(Radius::POPOVER)
            .when(!self.bare, |list| {
                list.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .child(way_glass(way, first, &theme)),
                )
            })
            .children(held)
            // A long menu, such as the playlists a song can go to, scrolls inside its glass.
            .child(
                div()
                    .id("menu-rows")
                    .debug_selector(|| "menu-rows".into())
                    .relative()
                    .flex()
                    .flex_col()
                    .when(self.apart.is_none(), |rows| rows.max_w(MENU_ROW_WIDEST))
                    .max_h(window.viewport_size().height - room * 2. - Space::XS * 2.)
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&scrolled)
                    .children(rows),
            )
            .on_mouse_down_out(move |_, window, cx| {
                if let Some(dismiss) = &dismiss_out {
                    dismiss(window, cx);
                }
            })
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                match key {
                    "escape" => {
                        if let Some(dismiss) = &dismiss {
                            dismiss(window, cx);
                        }
                    }
                    "down" | "up" => {
                        let delta = if key == "down" { 1 } else { -1 };
                        state.update(cx, |s, cx| {
                            let current = s.highlight.as_ref().and_then(|id| {
                                keys.iter().position(|key| key.as_ref() == Some(id))
                            });
                            let next = step_highlight(&enabled, current, delta);
                            s.highlight = next.and_then(|index| keys[index].clone());
                            // The existing motion scroll handle also tracks actual separators.
                            s.highlighted_child = next.map(|index| row_locations[index]);
                            if let Some(child) = s.highlighted_child {
                                scrolled.scroll_to_item(child);
                            }
                            cx.notify();
                        });
                    }
                    "enter" => {
                        if let Some(Some(action)) = state
                            .read(cx)
                            .highlight
                            .as_ref()
                            .and_then(|id| keys.iter().position(|key| key.as_ref() == Some(id)))
                            .and_then(|position| actions.get(position))
                        {
                            action(window, cx);
                            if let Some(dismiss) = &dismiss {
                                dismiss(window, cx);
                            }
                        }
                        // Even with no available action, Return belongs to this menu,
                        // not an underlying control.
                    }
                    _ => return,
                }
                // It was the menu's: what is under it, such as the full player, hears it no more.
                cx.stop_propagation();
            });
        if self.apart.is_some() {
            return list.into_any_element();
        }
        deferred(themed(
            theme.clone(),
            anchored()
                .anchor(if self.above {
                    Anchor::BottomLeft
                } else {
                    Anchor::TopLeft
                })
                .position(self.anchor)
                .snap_to_window_with_margin(WINDOW_MARGIN)
                .child(list),
        ))
        .priority(1)
        .into_any_element()
    }
}

// ── Tooltip ─────────────────────────────────────────────────────────────────────────────────

/// The windows that show no tooltips for now.
#[derive(Default)]
struct Hushed(HashSet<WindowId>);

impl Global for Hushed {}

/// Keeps the tooltips of `window` away while `hushed`. A menu in a window of its own does not cover
/// the button it came from as far as GPUI knows, so the button's name would come up beside it. The
/// menu also took the pointer's moves, so once it is gone the pointer is looked for before they come
/// back.
pub fn hush_tooltips(window: &mut Window, hushed: bool, cx: &mut App) {
    let id = window.window_handle().window_id();
    if hushed == is_hushed(window, cx) {
        return;
    }
    let windows = &mut cx.default_global::<Hushed>().0;
    if hushed {
        windows.insert(id);
    } else {
        window.defer(cx, move |window, cx| {
            window.find_pointer(cx);
            cx.default_global::<Hushed>().0.remove(&id);
        });
    }
}

fn is_hushed(window: &Window, cx: &App) -> bool {
    let id = window.window_handle().window_id();
    cx.try_global::<Hushed>()
        .is_some_and(|windows| windows.0.contains(&id))
}

struct TooltipView {
    text: SharedString,
}

impl Render for TooltipView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if is_hushed(window, cx) {
            return div().into_any_element();
        }
        let shown = crate::motion::appear("tooltip-comes", crate::Motion::Popup, window, cx);
        label(self.text.clone(), cx)
            .opacity(shown)
            .into_any_element()
    }
}

fn label(words: SharedString, cx: &App) -> Div {
    let theme = cx.global::<Theme>().clone();
    text(TextRole::Secondary, &theme)
        .relative()
        .px(Space::S)
        .py(Space::XS)
        .rounded(Radius::CONTROL)
        .text_color(theme.colors.text_primary)
        .child(glass_surface(Glass::Card, &theme))
        .child(words)
}

/// A tooltip that stands over the element it is put in, from its left edge and `gap` above it,
/// rather than beside the pointer. The element is `relative` or `absolute`.
pub(crate) fn label_above(
    words: SharedString,
    gap: Pixels,
    widest: Pixels,
    window: &Window,
    cx: &App,
) -> Div {
    let above = div().absolute().left_0().bottom_full().mb(gap).flex();
    if is_hushed(window, cx) {
        return above;
    }
    above.child(
        label(words, cx)
            .debug_selector(|| "label-above".into())
            .flex_none()
            .max_w(widest)
            .truncate(),
    )
}

/// A tooltip for GPUI's `.tooltip(...)` on a stateful element:
/// `div().id("x").tooltip(tooltip("Shuffle"))`. The accessible name stays on the control itself.
pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_window, cx| cx.new(|_| TooltipView { text: text.clone() }).into()
}

// ── Toast ───────────────────────────────────────────────────────────────────────────────────

/// A transient notice at the bottom of the window, above the player pill. When it appears and
/// goes away is the screen's business; this only draws it. Place it in a `relative` root.
#[derive(IntoElement)]
pub struct Toast {
    id: ElementId,
    message: SharedString,
    action: Option<(SharedString, OnClick)>,
    shown: f32,
    across: Option<(Pixels, Pixels)>,
    down: f32,
}

impl Toast {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
            action: None,
            shown: 1.,
            across: None,
            down: 0.,
        }
    }

    /// How far it has gone from above the player to the window's foot, from 0 to 1. The full player
    /// has its controls where the notice would otherwise be.
    pub fn down(mut self, part: f32) -> Self {
        self.down = part.clamp(0., 1.);
        self
    }

    /// What it is from the window's bottom edge.
    fn above(&self) -> Pixels {
        let player = Size::PLAYER_BOTTOM_CLEARANCE + Size::PLAYER_HEIGHT + Space::M;
        player + (Space::L - player) * self.down
    }

    /// Centres it over this span, as the player under it is, rather than over the window.
    pub fn across(mut self, left: Pixels, width: Pixels) -> Self {
        self.across = Some((left, width));
        self
    }

    /// How far it has risen from the player, from 0 to 1.
    pub fn shown(mut self, shown: f32) -> Self {
        self.shown = shown;
        self
    }

    /// A button after the message, such as "Undo".
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(on_click)));
        self
    }
}

impl RenderOnce for Toast {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let above = self.above();
        let action_id = (self.id.clone(), "action");
        // Its glass comes out of the player under it.
        let whole = window.viewport_size();
        let across = self
            .across
            .map_or(whole.width / 2., |(left, width)| left + width / 2.);
        let middle = point(whole.width.min(across), whole.height - above + Space::XL);
        let player = Source::from((
            Bounds::centered_at(middle, gpui::size(px(1.), px(1.))),
            px(0.),
        ));
        let opens = Opening {
            way: Way(self.shown),
            from: Some(player),
            at: middle,
            leaving: false,
            trails: px(0.),
            card: Rc::default(),
        };
        let held = opens.part().powi(3);
        let bubble = div()
            .id(self.id)
            .role(Role::Status)
            .aria_label(self.message.clone())
            .relative()
            .flex()
            .items_center()
            .gap(Space::M)
            .py(Space::S)
            .px(Space::L)
            .rounded(Radius::POPOVER)
            .child(opens.under(&theme))
            .child(
                opens.within(
                    text(TextRole::Body, &theme)
                        .relative()
                        .opacity(held)
                        .child(self.message),
                ),
            )
            .children(self.action.map(|(label, on_click)| {
                opens.within(
                    div().relative().opacity(held).child(
                        Button::new(action_id, label)
                            .style(ButtonStyle::Plain)
                            .on_click(move |event, window, cx| on_click(event, window, cx)),
                    ),
                )
            }));
        div()
            .absolute()
            .bottom(above)
            .map(|strip| match self.across {
                Some((left, width)) => strip.left(left).w(width),
                None => strip.left_0().right_0(),
            })
            .flex()
            .justify_center()
            .child(bubble)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sz(w: f32, h: f32) -> GpuiSize<Pixels> {
        GpuiSize {
            width: px(w),
            height: px(h),
        }
    }

    #[test]
    fn small_words_can_be_read_on_a_card_over_any_strong_cover() {
        let light = |color: gpui::Rgba| {
            let linear = |part: f32| {
                if part <= 0.04045 {
                    part / 12.92
                } else {
                    ((part + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        };
        // Covers as they were photographed through the glass, which is lighter or darker with the theme.
        let seen = [
            (false, [0xFA6E69, 0x6E64F0, 0x8C8C8C]),
            (true, [0x7D2D2D, 0x3C3CA0, 0x5A5A5A]),
        ];
        for (dark, covers) in seen {
            let theme = Theme::new(dark);
            let words = light(theme.colors.text_secondary.into());
            let wash = gpui::Rgba::from(theme.colors.glass_solid);
            for cover in covers {
                let cover = gpui::rgb(cover);
                let over = |cover: f32, wash: f32| cover + (wash - cover) * TO_READ;
                let behind = light(gpui::Rgba {
                    r: over(cover.r, wash.r),
                    g: over(cover.g, wash.g),
                    b: over(cover.b, wash.b),
                    a: 1.,
                });
                let contrast = (words.max(behind) + 0.05) / (words.min(behind) + 0.05);
                assert!(contrast >= 4.5, "{dark} {cover:?}: {contrast}");
            }
        }
    }

    #[test]
    fn a_notice_stands_on_the_player_or_under_the_full_players_controls() {
        let over_the_player = Toast::new("notice", "Added").above();
        assert!(over_the_player > Size::PLAYER_BOTTOM_CLEARANCE + Size::PLAYER_HEIGHT);
        // The full player leaves 56 under its controls, and a notice is no taller than 38.
        let at_the_foot = Toast::new("notice", "Added").down(1.).above();
        assert!(at_the_foot > px(0.) && at_the_foot + px(38.) < px(56.));
    }

    #[gpui::test]
    fn tooltips_are_kept_from_the_window_whose_menu_is_open_and_no_other(
        cx: &mut gpui::TestAppContext,
    ) {
        let windows = [(); 2].map(|_| cx.add_empty_window().window_handle());
        let mut hush = |hushed| {
            windows[0]
                .update(cx, |_, window, cx| hush_tooltips(window, hushed, cx))
                .unwrap();
            windows.map(|w| w.update(cx, |_, window, cx| is_hushed(window, cx)).unwrap())
        };
        assert_eq!(hush(true), [true, false]);
        assert_eq!(hush(false), [false, false]);
    }

    struct Lit(bool);

    impl Render for Lit {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                div()
                    .id("more")
                    .absolute()
                    .top(px(50.))
                    .left(px(50.))
                    .size(px(20.))
                    .on_hover(cx.listener(|lit, over: &bool, _, _| lit.0 = *over)),
            )
        }
    }

    #[gpui::test]
    fn a_button_the_pointer_left_for_the_menu_is_not_lit_once_the_menu_is_gone(
        cx: &mut gpui::TestAppContext,
    ) {
        let (lit, cx) = cx.add_window_view(|_, _| Lit(false));
        cx.simulate_mouse_move(point(px(60.), px(60.)), None, gpui::Modifiers::default());
        cx.update(|window, cx| hush_tooltips(window, true, cx));
        assert!(lit.read_with(cx, |lit, _| lit.0));
        // The menu's window has the moves. The test's system has the pointer in the corner.
        cx.update(|window, cx| hush_tooltips(window, false, cx));
        assert!(!lit.read_with(cx, |lit, _| lit.0));
    }

    #[test]
    fn what_a_growing_card_holds_stays_inside_its_round_corners() {
        let glass = Bounds::new(point(px(0.), px(0.)), gpui::size(px(200.), px(100.)));
        let seen = inside_corners(glass, px(40.));
        // The corner of what is seen is as far from the middle of the round one as its edge is.
        let away = px(40.) - seen.origin.x;
        assert!((f32::from(away) * 2_f32.sqrt() - 40.).abs() < 0.01);
        assert_eq!(seen.origin.x, seen.origin.y);
        assert_eq!(inside_corners(glass, px(-2.)), glass);
    }

    #[test]
    fn clamp_leaves_a_fitting_box_alone() {
        let p = clamp_to_window(
            point(px(100.), px(50.)),
            sz(200., 100.),
            sz(800., 600.),
            px(8.),
        );
        assert_eq!((f32::from(p.x), f32::from(p.y)), (100., 50.));
    }

    #[test]
    fn clamp_pulls_a_box_back_from_the_right_and_bottom() {
        let p = clamp_to_window(
            point(px(790.), px(590.)),
            sz(200., 100.),
            sz(800., 600.),
            px(8.),
        );
        assert_eq!((f32::from(p.x), f32::from(p.y)), (592., 492.));
    }

    #[test]
    fn clamp_keeps_the_margin_on_the_left_and_top() {
        let p = clamp_to_window(point(px(-5.), px(0.)), sz(10., 10.), sz(800., 600.), px(8.));
        assert_eq!((f32::from(p.x), f32::from(p.y)), (8., 8.));
    }

    #[test]
    fn clamp_pins_an_oversized_box_to_the_margin() {
        let p = clamp_to_window(
            point(px(300.), px(300.)),
            sz(900., 700.),
            sz(800., 600.),
            px(8.),
        );
        assert_eq!((f32::from(p.x), f32::from(p.y)), (8., 8.));
    }

    #[test]
    fn highlight_skips_disabled_rows_and_wraps() {
        let enabled = [true, false, true];
        assert_eq!(step_highlight(&enabled, None, 1), Some(0));
        assert_eq!(step_highlight(&enabled, Some(0), 1), Some(2));
        assert_eq!(step_highlight(&enabled, Some(2), 1), Some(0));
        assert_eq!(step_highlight(&enabled, None, -1), Some(2));
        assert_eq!(step_highlight(&enabled, Some(0), -1), Some(2));
    }

    // Use the actual rendered Menu, keyboard highlight, and event callback. A row
    // can become unavailable without the pointer or keyboard moving to another row.
    #[gpui::test]
    fn dynamically_disabled_highlight_never_runs_its_callback_on_enter(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::cell::Cell;
        struct Fixture {
            disabled: bool,
            open: bool,
            dismissed: u32,
            first: Rc<Cell<u32>>,
            second: Rc<Cell<u32>>,
        }

        impl Render for Fixture {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let first = self.first.clone();
                let second = self.second.clone();
                let fixture = cx.entity().downgrade();
                div().size_full().children(self.open.then(|| {
                    Menu::new("dynamic-menu-fixture", "Two actions")
                        .anchor(point(px(20.), px(20.)))
                        .item(
                            MenuItem::new("first", "First action")
                                .disabled(self.disabled)
                                .on_click(move |_, _| first.set(first.get() + 1)),
                        )
                        .item(
                            MenuItem::new("second", "Second action")
                                .on_click(move |_, _| second.set(second.get() + 1)),
                        )
                        .on_dismiss(move |_, cx| {
                            let _ = fixture.update(cx, |fixture, cx| {
                                fixture.open = false;
                                fixture.dismissed += 1;
                                cx.notify();
                            });
                        })
                }))
            }
        }

        let first = Rc::new(Cell::new(0));
        let second = Rc::new(Cell::new(0));
        let (fixture, cx) = cx.add_window_view(|_, cx| {
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
            Fixture {
                disabled: false,
                open: true,
                dismissed: 0,
                first: first.clone(),
                second: second.clone(),
            }
        });
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let highlight = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, _| {
                let tree: serde_json::Value =
                    serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                tree["active_descendant_focus"].as_str().and_then(|id| {
                    tree["nodes"][id]["aria"]["label"]
                        .as_str()
                        .map(str::to_owned)
                })
            })
        };
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(highlight(cx).as_deref(), Some("First action"));

        fixture.update(cx, |fixture, cx| {
            fixture.disabled = true;
            cx.notify();
        });
        cx.run_until_parked();
        // No new highlight movement before Return: the first item lost availability.
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(first.get(), 0, "the disabled callback must never execute");
        assert_eq!(
            second.get(),
            0,
            "do not silently retarget to a different action"
        );
        assert!(fixture.read_with(cx, |fixture, _| fixture.open && fixture.dismissed == 0));
        assert!(
            highlight(cx).is_none(),
            "do not report a disabled row as the active action"
        );

        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(highlight(cx).as_deref(), Some("Second action"));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!((first.get(), second.get()), (0, 1));
        assert!(fixture.read_with(cx, |fixture, _| !fixture.open && fixture.dismissed == 1));

        fixture.update(cx, |fixture, cx| {
            fixture.open = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(highlight(cx).as_deref(), Some("Second action"));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!((first.get(), second.get()), (0, 1));
        assert!(fixture.read_with(cx, |fixture, _| !fixture.open && fixture.dismissed == 2));
    }

    #[gpui::test]
    fn highlighted_action_does_not_revive_after_it_is_removed(cx: &mut gpui::TestAppContext) {
        use std::cell::Cell;

        struct Fixture {
            mode: u8,
            picked: Rc<Cell<u32>>,
        }

        impl Render for Fixture {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let first = self.picked.clone();
                let other = self.picked.clone();
                let mut menu = Menu::new("identity-menu", "Actions").anchor(point(px(8.), px(8.)));
                if self.mode != 1 {
                    menu = menu.item(
                        MenuItem::new("selected", "Selected")
                            .on_click(move |_, _| first.set(first.get() + 1)),
                    );
                }
                menu = menu.item(
                    MenuItem::new("other", "Other")
                        .on_click(move |_, _| other.set(other.get() + 10)),
                );
                div().size_full().child(menu)
            }
        }

        let picked = Rc::new(Cell::new(0));
        let (fixture, cx) = cx.add_window_view(|_, cx| {
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
            Fixture {
                mode: 0,
                picked: picked.clone(),
            }
        });
        cx.run_until_parked();
        let mode = |mode, cx: &mut gpui::VisualTestContext| {
            fixture.update(cx, |fixture, cx| {
                fixture.mode = mode;
                cx.notify();
            });
            cx.run_until_parked();
        };
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        mode(1, cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(picked.get(), 0);
        mode(0, cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(picked.get(), 0, "the old action must not revive");
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        assert_eq!(picked.get(), 1);
    }

    #[test]
    fn duplicate_action_ids_are_not_keyboard_identities() {
        assert_eq!(
            unique_item_keys(&["a".into(), "b".into(), "a".into()]),
            vec![None, Some("b".into()), None]
        );
    }

    #[gpui::test]
    fn keyboard_highlight_scrolls_long_menus_past_separators(cx: &mut gpui::TestAppContext) {
        use std::cell::Cell;

        struct Fixture(Rc<Cell<Option<usize>>>);

        impl Render for Fixture {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let mut menu =
                    Menu::new("long-menu-fixture", "Playlists").anchor(point(px(8.), px(8.)));
                for i in 0..24 {
                    if i % 3 == 0 {
                        menu = menu.item(MenuItem::separator());
                    }
                    let chosen = self.0.clone();
                    menu = menu.item(
                        MenuItem::new(format!("playlist-{i}"), format!("Playlist {i}"))
                            .checked(true)
                            .on_click(move |_, _| chosen.set(Some(i))),
                    );
                }
                div().size_full().child(menu)
            }
        }

        let chosen = Rc::new(Cell::new(None));
        let (_, cx) = cx.add_window_view(|_, cx| {
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
            Fixture(chosen.clone())
        });
        cx.simulate_resize(gpui::size(px(400.), px(250.)));
        cx.run_until_parked();
        let visible = |label: &'static str, cx: &mut gpui::VisualTestContext| {
            let viewport = cx.debug_bounds("menu-rows").unwrap();
            let check = cx.debug_bounds(label).unwrap();
            check.top() >= viewport.top() && check.bottom() <= viewport.bottom()
        };
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        assert!(
            visible("checked-Playlist 23", cx),
            "wrapped to the last row"
        );

        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert!(
            visible("checked-Playlist 0", cx),
            "wrapped back to the first row"
        );

        cx.simulate_keystrokes("up enter");
        cx.run_until_parked();
        assert_eq!(chosen.get(), Some(23));
    }

    #[test]
    fn highlight_with_nothing_enabled_is_none() {
        assert_eq!(step_highlight(&[false, false], None, 1), None);
        assert_eq!(step_highlight(&[], None, 1), None);
    }
}

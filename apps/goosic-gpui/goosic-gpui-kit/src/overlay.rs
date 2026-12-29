//! Things that float above the page: [`Popover`], [`Menu`], [`tooltip`] and [`Toast`].
//!
//! Popovers and menus are drawn with GPUI's `deferred(anchored(..))`, which paints them after
//! everything else so nothing can cover them, and snaps them inside the window. They sit on a
//! `Glass::Card` surface (solid under reduced transparency, which `glass_surface` handles).
//! Dismissal is the screen's decision: the component reports a mouse down outside it or Escape
//! through `on_dismiss` and never closes itself, because only the screen owns whether it is open.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{
    anchored, deferred, div, point, prelude::*, px, Anchor, AnyView, AnyWindowHandle, App, Context,
    Div, ElementId, Entity, FocusHandle, Global, IntoElement, MouseDownEvent, Pixels, Point,
    Render, Role, SharedString, Size as GpuiSize, Window, WindowId,
};

use crate::components::{draw_glyph, focus_ring, text, Artwork, Face, Glyph};
use crate::components::{Button, ButtonStyle, OnClick};
use crate::glass::glass_surface;
use crate::icons::Icon;
use crate::motion::{appear, hover_fill};
use crate::tokens::{Glass, Motion, Radius, Size, Space, TextRole, Theme};

/// What a menu item or a dismissal does.
pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Space kept between an overlay and the window's edge.
const WINDOW_MARGIN: Pixels = px(8.);

/// How far an overlay travels as it opens.
const OPENS_FROM: Pixels = px(8.);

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

// ── Shared state: focus and highlight ───────────────────────────────────────────────────────

struct OverlayState {
    focus: FocusHandle,
    focused: bool,
    highlight: Option<usize>,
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
            children: Vec::new(),
            on_dismiss: None,
        }
    }

    /// The window position of its top-left corner; it snaps inside the window.
    pub fn anchor(mut self, anchor: Point<Pixels>) -> Self {
        self.anchor = anchor;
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
        let state = overlay_state(&self.id, None, window, cx);
        let focus = state.read(cx).focus.clone();
        let shown = appear((self.id.clone(), "shown"), Motion::Popup, window, cx);
        let dismiss_out = self.on_dismiss.clone();
        let dismiss_key = self.on_dismiss;
        let surface = div()
            .id(self.id)
            .role(Role::Dialog)
            .aria_label(self.label)
            .track_focus(&focus)
            .relative()
            .rounded(Radius::POPOVER)
            .p(Space::M)
            .top(OPENS_FROM * (shown - 1.))
            .opacity(shown)
            .child(glass_surface(Glass::Card, &theme))
            .children(self.children)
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
            });
        deferred(
            anchored()
                .position(self.anchor)
                .snap_to_window_with_margin(WINDOW_MARGIN)
                .child(surface),
        )
        .priority(1)
    }
}

// ── Menu ────────────────────────────────────────────────────────────────────────────────────

enum MenuEntry {
    Item(MenuItem),
    Separator,
}

/// One row of a [`Menu`], or [`MenuItem::separator`].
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
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    label: SharedString,
    anchor: Point<Pixels>,
    above: bool,
    entries: Vec<MenuEntry>,
    focus: Option<FocusHandle>,
    on_dismiss: Option<Callback>,
    /// The window it belongs to, when it has one of its own, and the room it leaves round itself.
    apart: Option<(AnyWindowHandle, Pixels)>,
    /// Whether that window is the menu's surface, and the menu draws none.
    bare: bool,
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
            above: false,
            entries: Vec::new(),
            focus: None,
            on_dismiss: None,
            apart: None,
            bare: false,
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
        let measure = |words: &SharedString, role: TextRole| {
            let style = theme.text(role);
            let mut font = gpui::font(crate::tokens::UI_FONT);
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
        };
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
        let state = overlay_state(&self.id, self.focus, window, cx);
        let focus = state.read(cx).focus.clone();
        let highlight = state.read(cx).highlight;
        let shown = appear((self.id.clone(), "shown"), Motion::Popup, window, cx);
        if let Some((owner, _)) = self.apart {
            for entry in &mut self.entries {
                if let MenuEntry::Item(item) = entry {
                    item.on_click = item.on_click.take().map(|act| elsewhere(act, owner));
                }
            }
            self.on_dismiss = self.on_dismiss.map(|act| elsewhere(act, owner));
        }
        let dismiss = self.on_dismiss;
        // It comes out of whatever opened it.
        let from = if self.bare {
            px(0.)
        } else if self.above {
            OPENS_FROM
        } else {
            -OPENS_FROM
        };
        let room = self
            .apart
            .map_or(WINDOW_MARGIN + Space::XS, |(_, margin)| margin);

        // What each enabled-or-not row does, by row index among items, for the keyboard.
        let mut enabled = Vec::new();
        let mut actions: Vec<Option<Callback>> = Vec::new();
        let size_of_set = self
            .entries
            .iter()
            .filter(|e| matches!(e, MenuEntry::Item(_)))
            .count();
        for entry in &self.entries {
            if let MenuEntry::Item(item) = entry {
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

        let mut rows = Vec::new();
        let mut index = 0usize;
        for entry in self.entries {
            let item = match entry {
                MenuEntry::Separator => {
                    rows.push(
                        div()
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
            let highlighted = !item.disabled && highlight == Some(position);
            let row_id = item.id.clone();
            let height = item.height();
            let mut row = div()
                .id(item.id)
                .relative()
                .role(Role::MenuItem)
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
                .children(
                    item.shortcut
                        .map(|shortcut| text(TextRole::Secondary, &theme).child(shortcut)),
                )
                .when(item.checked, |row| {
                    row.child(
                        div()
                            .flex_none()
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
            rows.push(row.into_any_element());
        }

        let dismiss_out = dismiss.clone();
        let list = div()
            .id(self.id)
            .role(Role::Menu)
            .aria_label(self.label)
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_col()
            .min_w(narrowest)
            .when(self.apart.is_some(), |list| list.w_full())
            .p(Space::XS)
            .rounded(Radius::POPOVER)
            .top(from * (1. - shown))
            .opacity(shown)
            .occlude()
            .when(!self.bare, |list| {
                list.child(glass_surface(Glass::Card, &theme))
            })
            // A long menu, such as the playlists a song can go to, scrolls inside its glass.
            .child(
                div()
                    .id("menu-rows")
                    .flex()
                    .flex_col()
                    .when(self.apart.is_none(), |rows| rows.max_w(MENU_ROW_WIDEST))
                    .max_h(window.viewport_size().height - room * 2. - Space::XS * 2.)
                    .overflow_y_scroll()
                    .restrict_scroll_to_axis()
                    .children(rows.into_iter().map(|row| div().flex_none().child(row))),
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
                            s.highlight = step_highlight(&enabled, s.highlight, delta);
                            cx.notify();
                        });
                    }
                    "enter" => {
                        if let Some(Some(action)) = state
                            .read(cx)
                            .highlight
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
        deferred(
            anchored()
                .anchor(if self.above {
                    Anchor::BottomLeft
                } else {
                    Anchor::TopLeft
                })
                .position(self.anchor)
                .snap_to_window_with_margin(WINDOW_MARGIN)
                .child(list),
        )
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
        label(self.text.clone(), cx).into_any_element()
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
}

impl Toast {
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
            action: None,
            shown: 1.,
            across: None,
        }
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
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let above_player = Size::PLAYER_BOTTOM_CLEARANCE + Size::PLAYER_HEIGHT + Space::M;
        let action_id = (self.id.clone(), "action");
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
            .child(glass_surface(Glass::Card, &theme))
            .child(text(TextRole::Body, &theme).child(self.message))
            .children(self.action.map(|(label, on_click)| {
                Button::new(action_id, label)
                    .style(ButtonStyle::Plain)
                    .on_click(move |event, window, cx| on_click(event, window, cx))
            }));
        div()
            .absolute()
            .bottom(above_player - px(28.) * (1. - self.shown))
            .opacity(self.shown.clamp(0., 1.))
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

    #[test]
    fn highlight_with_nothing_enabled_is_none() {
        assert_eq!(step_highlight(&[false, false], None, 1), None);
        assert_eq!(step_highlight(&[], None, 1), None);
    }
}

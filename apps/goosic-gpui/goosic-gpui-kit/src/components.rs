//! The building blocks every screen is made from (contract C3).
//!
//! Every interactive component takes its accessible name in its constructor, so a screen cannot
//! build one without it. That is the kit's answer to GPUI exposing nothing it was not told about
//! (prototypes/gpui-shell/FINDINGS.md, question 3): the label is not optional, so it cannot be
//! forgotten. Visual text and the accessible name are the same string unless the component says
//! otherwise; an icon-only control's name is its tooltip.
//!
//! Components read the [`Theme`](crate::Theme) global and never Goosic's state: they take values
//! and callbacks, and the shell binds them to `ShellState`.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, img, point, prelude::*, px, AccessibleAction, App, ClickEvent, ElementId, FocusHandle,
    FontWeight, Hsla, ImageSource, MouseButton, ObjectFit, Pixels, Role, ScrollHandle,
    SharedString, Toggled, Transformation, Window,
};

use crate::glass::glass_surface;
use crate::icons::{icon, Icon};
use crate::keys::{is_space, SONG};
use crate::motion::{self, blend, follow, follow_after, hover_fill, touched, Marker, Touched};
use crate::overlay::tooltip;
use crate::timeline::Drag;
use crate::tokens::{
    Glass, Motion, Radius, Size, Space, TextRole, Theme, ARRIVAL_HEADING_RISE, ARRIVAL_ITEM_RISE,
};

/// What a click does. Shared so a component can hand it to more than one element.
pub type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// What a value change does: a slider's new position, a switch's new state.
pub type OnChange<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

pub(crate) fn text(role: TextRole, theme: &Theme) -> gpui::Div {
    let style = theme.text(role);
    div()
        .font_family(style.family)
        .text_size(style.size)
        .line_height(style.line_height)
        .font_weight(style.weight)
        .text_color(style.color)
}

// ── Keyboard focus ──────────────────────────────────────────────────────────────────────────

/// How far the ring sits outside the control, and how thick it is.
const RING: Pixels = px(2.);
const SHELF_ARROW: Pixels = px(30.);

/// The ring's colour: the primary text colour at 70%, or fully opaque under increased contrast.
/// It reads on glass and on plain pages, light and dark, and stays distinct from a selection fill.
pub(crate) fn ring_color(theme: &Theme) -> Hsla {
    theme
        .colors
        .text_primary
        .opacity(if theme.increase_contrast { 1. } else { 0.7 })
}

/// A tab stop for the control with this id, and whether to draw its ring now. The ring shows
/// only for keyboard focus, as on Windows: a click focuses the control without drawing it.
pub(crate) fn focus_state(
    id: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> (FocusHandle, bool) {
    let state = window.use_keyed_state((id.clone(), "kit-focus"), cx, |_, cx| {
        cx.focus_handle().tab_index(0).tab_stop(true)
    });
    let handle = state.read(cx).clone();
    let visible = handle.is_focused(window) && window.last_input_was_keyboard();
    (handle, visible)
}

/// The focus ring: a 2px border drawn just outside the control, with the control's own corner
/// radius. It is an absolutely positioned overlay, so it never shifts layout and never fills the
/// control. The parent must be `relative()`.
pub(crate) fn focus_ring(theme: &Theme, radius: Pixels) -> gpui::Div {
    div()
        .absolute()
        .top(-RING)
        .left(-RING)
        .right(-RING)
        .bottom(-RING)
        .rounded(radius + RING)
        .border(RING)
        .border_color(ring_color(theme))
}

// ── Glyphs ──────────────────────────────────────────────────────────────────────────────────

/// What a control draws as its icon: one of the kit's icons, or a character.
#[derive(Clone)]
pub enum Glyph {
    Icon(Icon),
    Text(SharedString),
}

impl From<Icon> for Glyph {
    fn from(icon: Icon) -> Self {
        Self::Icon(icon)
    }
}

impl From<&'static str> for Glyph {
    fn from(text: &'static str) -> Self {
        Self::Text(text.into())
    }
}

impl From<SharedString> for Glyph {
    fn from(text: SharedString) -> Self {
        Self::Text(text)
    }
}

/// The glyph `size` high, in `color`. An SVG does not inherit the text colour, so it is given.
pub(crate) fn draw_glyph(glyph: Glyph, size: Pixels, color: Hsla) -> gpui::AnyElement {
    match glyph {
        Glyph::Icon(which) => icon(which)
            .size(size)
            .flex_none()
            .text_color(color)
            .into_any_element(),
        Glyph::Text(text) => div().text_size(size).child(text).into_any_element(),
    }
}

/// The glyph under a press: smaller and fainter until it is let go, then springing back
/// (NativeMacPlayerButtonStyle). Only its drawing changes, never the layout.
fn pressed_glyph(which: Icon, size: Pixels, color: Hsla, scale: f32, alpha: f32) -> gpui::Svg {
    let at = Transformation::scale(gpui::size(scale, scale)).with_alpha(alpha);
    icon(which)
        .size(size)
        .flex_none()
        .text_color(color)
        .with_transformation(at)
}

/// How small and how faint a control goes while it is pressed.
const PRESSED: f32 = 0.88;
const PRESSED_ALPHA: f32 = 0.72;

/// A button's symbol. When the control changes what it does, the new symbol grows in where the
/// old one shrinks away (NativeMacSymbolTransition).
fn symbol(
    id: &ElementId,
    glyph: Glyph,
    size: Pixels,
    color: Hsla,
    touch: Touched,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let Glyph::Icon(which) = glyph else {
        return draw_glyph(glyph, size, color);
    };
    let swaps = window.use_keyed_state((id.clone(), "symbol"), cx, |_, _| (which, which, 0u32));
    let (old, count) = swaps.update(cx, |(now, before, count), _| {
        if *now != which {
            (*before, *now, *count) = (*now, which, *count + 1);
        }
        (*before, *count)
    });
    let part = follow(
        (id.clone(), "symbol"),
        count as f32,
        Motion::Symbol,
        window,
        cx,
    );
    let part = 1. - (count as f32 - part).clamp(0., 1.);
    let (scale, alpha) = (touch.scale(PRESSED), touch.scale(PRESSED_ALPHA).min(1.));
    div()
        .relative()
        .size(size)
        .flex_none()
        .when(part < 1., |both| {
            let going = pressed_glyph(old, size, color, scale * (1. - 0.4 * part), 1. - part);
            both.child(going.absolute().top_0().left_0())
        })
        .child(
            pressed_glyph(which, size, color, scale * (0.6 + 0.4 * part), alpha * part)
                .absolute()
                .top_0()
                .left_0(),
        )
        .into_any_element()
}

/// The light under the pointer, over whatever the control is made of.
fn light(color: Hsla, radius: Pixels, touch: Touched) -> Option<gpui::Div> {
    (touch.hover > 0.).then(|| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .rounded(radius)
            .bg(color.opacity(touch.hover))
    })
}

// ── Buttons ─────────────────────────────────────────────────────────────────────────────────

/// How far a button's label and its answer rise as one takes the other's place.
const ANSWER_RISE: Pixels = px(8.);

/// How a button presents itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonStyle {
    /// The page's main action: Play on an album page.
    Primary,
    /// A secondary action beside a primary one: Shuffle.
    #[default]
    Secondary,
    /// A control floating over content, on its own glass: the full player's buttons.
    Glass,
    /// Text or an icon with no fill until hovered: toolbar and player bar buttons.
    Plain,
}

/// A button with a visible label, and optionally an icon before it.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<Glyph>,
    style: ButtonStyle,
    capsule: Option<Pixels>,
    disabled: bool,
    answer: Option<(SharedString, bool)>,
    on_click: Option<OnClick>,
}

impl Button {
    /// `label` is both what the button says and what a screen reader reads.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            style: ButtonStyle::default(),
            capsule: None,
            disabled: false,
            answer: None,
            on_click: None,
        }
    }

    /// While `done`, a check and these words stand where the label does. It is still the same
    /// button, and is read out as what it does; whoever sets this says the outcome elsewhere.
    /// It also dims softly, and not at all when it is unavailable only for a moment.
    pub fn answer(mut self, words: impl Into<SharedString>, done: bool) -> Self {
        self.answer = Some((words.into(), done));
        self
    }

    /// A symbol drawn before the label, as text (an SF Symbols-style glyph or an emoji) until
    /// the kit's icon set lands in phase 1.
    pub fn icon(mut self, icon: impl Into<Glyph>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    /// A glass capsule `width` wide: a page's main action.
    pub fn capsule(mut self, width: Pixels) -> Self {
        self.capsule = Some(width);
        self.style = ButtonStyle::Glass;
        self
    }

    /// A disabled button stays in the accessibility tree and says it is unavailable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let colors = &theme.colors;
        let (fill, fg, hover) = match self.style {
            ButtonStyle::Primary => (
                Some(colors.accent),
                colors.on_accent,
                colors.accent.opacity(0.85),
            ),
            ButtonStyle::Secondary => (Some(colors.fill), colors.text_primary, colors.fill_hover),
            ButtonStyle::Glass | ButtonStyle::Plain => {
                (None, colors.text_primary, colors.fill_hover)
            }
        };
        let (focus, ring) = focus_state(&self.id, window, cx);
        let (touch, watch) = touched(&self.id, window, cx);
        let radius = if self.capsule.is_some() {
            Size::TRANSPORT / 2.
        } else {
            Radius::CONTROL
        };
        let mut button = div()
            .id(self.id.clone())
            .role(Role::Button)
            .aria_label(self.label.clone())
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .gap(Space::XS)
            .h(Size::CONTROL_HEIGHT)
            .min_w(Size::MIN_HIT_TARGET)
            .px(Space::M)
            .rounded(radius)
            .when_some(self.capsule, |button, width| {
                button.w(width).h(Size::TRANSPORT).flex_none()
            })
            .text_color(fg)
            .when_some(fill, |button, fill| button.bg(fill));
        if self.style == ButtonStyle::Glass {
            let glass = if self.capsule.is_some() {
                Glass::Capsule
            } else {
                Glass::Control
            };
            button = button.child(glass_surface(glass, &theme));
        }
        let dimmed = if self.disabled { 1. } else { 0. };
        let dimmed = match &self.answer {
            Some(_) => {
                let id = (self.id.clone(), "dimmed");
                let wait = Duration::from_millis(250);
                follow_after(id, dimmed, Motion::Hover, wait, window, cx)
            }
            None => dimmed,
        };
        button = button.opacity(1. - 0.6 * dimmed);
        if self.disabled {
            return button
                .aria_disabled(true)
                .child(label_row(self.icon, self.label, &theme, fg));
        }
        let on_click = self.on_click;
        let id = (self.id, "answered");
        let answer = self.answer.map(|(words, done)| {
            let at = if done { 1. } else { 0. };
            (words, follow(id, at, Motion::Symbol, window, cx))
        });
        let said = answer.as_ref().map_or(0., |answer| answer.1);
        button = match fill.filter(|_| self.style == ButtonStyle::Primary) {
            Some(fill) => button.bg(blend(fill, hover, touch.hover)),
            None => button.children(light(hover, radius, touch)),
        };
        button
            .child(watch)
            .cursor_pointer()
            .track_focus(&focus)
            .when_some(on_click, |button, handler| {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(
                label_row(self.icon, self.label, &theme, fg)
                    .top(ANSWER_RISE * -said)
                    .opacity(touch.scale(PRESSED_ALPHA).min(1.) * (1. - said)),
            )
            .children(answer.filter(|_| said > 0.).map(|(words, said)| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        label_row(Some(Icon::Check.into()), words, &theme, fg)
                            .top(ANSWER_RISE * (1. - said))
                            .opacity(said),
                    )
            }))
            .when(ring, |button| button.child(focus_ring(&theme, radius)))
    }
}

/// The label takes the button's foreground, not the role's colour: a primary button's text sits on
/// the accent.
fn label_row(icon: Option<Glyph>, label: SharedString, theme: &Theme, color: Hsla) -> gpui::Div {
    text(TextRole::Control, theme)
        .text_color(color)
        .relative()
        .flex()
        .items_center()
        .gap(Space::XS)
        .when_some(icon, |row, glyph| {
            row.child(draw_glyph(glyph, px(16.), color))
        })
        .child(label)
}

/// A button that shows only an icon. Its accessible name is required and becomes its tooltip.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Glyph,
    label: SharedString,
    size: Pixels,
    glyph: Option<Pixels>,
    style: ButtonStyle,
    selected: Option<bool>,
    solid: bool,
    quiet: bool,
    disabled: bool,
    shown: f32,
    on_click: Option<OnClick>,
}

impl IconButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<Glyph>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            size: Size::CONTROL_HEIGHT,
            glyph: None,
            style: ButtonStyle::Plain,
            selected: None,
            solid: false,
            quiet: false,
            disabled: false,
            shown: 1.,
            on_click: None,
        }
    }

    /// The square it occupies; never below the minimum hit target.
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size.max(Size::MIN_HIT_TARGET);
        self
    }

    /// How large the glyph is drawn, when half the button is not right for it.
    pub fn glyph_size(mut self, size: Pixels) -> Self {
        self.glyph = Some(size);
        self
    }

    /// The Mac's shelf arrows are 30, a little under the minimum target; with 8 between them each
    /// still has more than that to itself.
    fn shelf_arrow(mut self) -> Self {
        self.size = SHELF_ARROW;
        self
    }

    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    /// How opaque it is, while something else takes its place.
    pub fn fades(mut self, shown: f32) -> Self {
        self.shown = shown;
        self
    }

    /// For a toggle such as Like or Shuffle: announced as pressed or not.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Selected, it is a full circle with the glyph cut out of it, as in the mini player's capsule.
    pub fn solid(mut self) -> Self {
        self.solid = true;
        self
    }

    /// Drawn like secondary text until it is selected: the mini player's Shuffle and Repeat.
    pub fn quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let hover = theme.colors.fill_hover;
        let (focus, ring) = focus_state(&self.id, window, cx);
        let (touch, watch) = touched(&self.id, window, cx);
        let selected = self.selected == Some(true);
        let chosen = follow(
            (self.id.clone(), "chosen"),
            if selected { 1. } else { 0. },
            Motion::Hover,
            window,
            cx,
        );
        let id = self.id.clone();
        let color = match (selected, self.solid) {
            (true, true) => theme.colors.on_accent,
            (true, false) => theme.colors.accent,
            (false, _) if self.quiet => theme.colors.text_secondary,
            (false, _) => theme.colors.text_primary,
        };
        let fill = if self.solid {
            theme.colors.accent
        } else {
            theme.colors.selection
        };
        let mut button = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .when_some(self.selected, |button, on| {
                button.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .size(self.size)
            .rounded_full()
            .text_color(color)
            // The accent is the text colour, so a pressed toggle is told apart by its fill.
            .when(chosen > 0., |button| button.bg(fill.opacity(chosen)))
            .opacity(self.shown)
            .tooltip(tooltip(self.label.clone()));
        if self.style == ButtonStyle::Glass {
            button = button.child(glass_surface(Glass::Control, &theme));
        }
        let glyph = self.glyph.unwrap_or(self.size * 0.5);
        let touch = if self.disabled {
            Touched::default()
        } else {
            touch
        };
        let icon = symbol(&id, self.icon, glyph, color, touch, window, cx);
        if self.disabled {
            return button
                .aria_disabled(true)
                .opacity(0.4 * self.shown)
                .child(icon);
        }
        let on_click = self.on_click;
        button
            .children(light(hover, self.size / 2., touch))
            .child(watch)
            .cursor_pointer()
            .track_focus(&focus)
            .when_some(on_click, |button, handler| {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(icon)
            .when(ring, |button| {
                button.child(focus_ring(&theme, self.size / 2.))
            })
    }
}

// ── Switch ──────────────────────────────────────────────────────────────────────────────────

/// An on/off setting, labelled by the text beside it.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    on: bool,
    bare: bool,
    on_change: Option<OnChange<bool>>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            bare: false,
            on_change: None,
        }
    }

    /// Only the switch is drawn, for a row that already names it. It is announced all the same.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let on = self.on;
        let slid = follow(
            (self.id.clone(), "slid"),
            if on { 1. } else { 0. },
            Motion::Toggle,
            window,
            cx,
        );
        let track = blend(theme.colors.fill_strong, theme.colors.accent, slid);
        let knob = div()
            .absolute()
            .top(px(2.))
            .left(px(2. + 18. * slid))
            .size(px(18.))
            .rounded_full()
            // On the accent the knob takes the colour that reads on it: black on a white track.
            .bg(blend(gpui::white(), theme.colors.on_accent, slid))
            .shadow_sm();
        let toggle = div()
            .relative()
            .w(px(40.))
            .h(px(22.))
            .rounded_full()
            .bg(track)
            .child(knob)
            .when(ring, |toggle| toggle.child(focus_ring(&theme, px(11.))));
        let on_change = self.on_change;
        div()
            .id(self.id)
            .role(Role::Switch)
            .aria_label(self.label.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .track_focus(&focus)
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .gap(Space::M)
            .min_h(Size::MIN_HIT_TARGET)
            .when(!self.bare, |row| {
                row.child(text(TextRole::Body, &theme).child(self.label))
            })
            .child(toggle)
            .when_some(on_change, |row, handler| {
                row.on_click(move |_, window, cx| handler(!on, window, cx))
            })
    }
}

// ── Slider ──────────────────────────────────────────────────────────────────────────────────

/// A value between 0 and 1: volume, or a seek bar when `seek` is set.
///
/// Pointer: press or drag anywhere on the track. Screen readers: Increment and Decrement move
/// it by `step`. Keyboard: Tab reaches it, and Left, Right, Down and Up move it by `step`.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    label: SharedString,
    value: f32,
    step: f32,
    value_text: Option<SharedString>,
    seek: bool,
    on_change: Option<OnChange<f32>>,
}

impl Slider {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, value: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: value.clamp(0., 1.),
            step: 0.05,
            value_text: None,
            seek: false,
            on_change: None,
        }
    }

    /// How far one Increment or Decrement moves it.
    pub fn step(mut self, step: f32) -> Self {
        self.step = step.clamp(0.001, 1.);
        self
    }

    /// What a screen reader says for the value, such as "1:29 of 3:33"; a percentage otherwise.
    pub fn value_text(mut self, text: impl Into<SharedString>) -> Self {
        self.value_text = Some(text.into());
        self
    }

    /// Draws it as the player's seek bar: thinner, white over artwork.
    pub fn seek(mut self) -> Self {
        self.seek = true;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let value = self.value;
        let step = self.step;
        let track_height = if self.seek { px(4.) } else { px(5.) };
        let filled: Hsla = theme.colors.accent;
        // The thumb is always shown on a value slider; a timeline shows it while hovered, as
        // the Mac and Windows players do.
        let group: SharedString = format!("slider-{:?}", self.id).into();
        let thumb = div()
            .absolute()
            .top(track_height / 2. - px(6.))
            .left(gpui::relative(value))
            .ml(px(-6.))
            .size(px(12.))
            .rounded_full()
            .bg(theme.colors.accent)
            .shadow_sm()
            .when(self.seek, |thumb| {
                thumb
                    .opacity(0.)
                    .group_hover(group.clone(), |style| style.opacity(1.))
            });
        let on_change = self.on_change;
        let moved: OnChange<f32> = on_change
            .clone()
            .unwrap_or_else(|| Rc::new(|_, _: &mut Window, _: &mut App| {}));
        let drag = Drag::new(&self.id, moved, Rc::new(|_, _, _| {}), window, cx);
        let value_text = self
            .value_text
            .unwrap_or_else(|| format!("{}%", (value * 100.).round()).into());

        let track = div()
            .relative()
            .w_full()
            .h(track_height)
            .rounded_full()
            .bg(theme.colors.fill_strong)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(gpui::relative(value))
                    .rounded_full()
                    .bg(filled),
            )
            .child(thumb)
            .child(drag.area());

        let mut slider = div()
            .id(self.id)
            .role(Role::Slider)
            .group(group)
            .aria_label(self.label)
            .aria_numeric_value(value as f64)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(1.)
            .aria_numeric_value_step(step as f64)
            .aria_value(value_text)
            .track_focus(&focus)
            .relative()
            .flex()
            .items_center()
            .min_h(Size::MIN_HIT_TARGET)
            .w_full()
            .child(track)
            .when(ring, |slider| {
                slider.child(focus_ring(&theme, Radius::CONTROL))
            });
        if let Some(handler) = on_change {
            let up = handler.clone();
            let keys = handler.clone();
            let down = handler;
            slider = slider
                .cursor_pointer()
                .on_key_down(move |event, window, cx| {
                    // Modified arrows belong to the window's transport shortcuts, not the slider.
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    if let Some(next) = step_value(value, step, event.keystroke.key.as_str()) {
                        keys(next, window, cx);
                        cx.stop_propagation();
                    }
                })
                .on_mouse_down(MouseButton::Left, drag.press())
                .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                    up((value + step).min(1.), window, cx)
                })
                .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                    down((value - step).max(0.), window, cx)
                });
        }
        slider
    }
}

/// The value an arrow key moves a slider to, or `None` for any other key or at an end where
/// nothing would change. Right and Up increase; Left and Down decrease; the result stays in 0..=1.
pub fn step_value(value: f32, step: f32, key: &str) -> Option<f32> {
    let next = match key {
        "right" | "up" => (value + step).min(1.),
        "left" | "down" => (value - step).max(0.),
        _ => return None,
    };
    ((next - value).abs() > f32::EPSILON).then_some(next)
}

// ── Rows, cards and shelves ─────────────────────────────────────────────────────────────────

/// What a card or row shows as its picture.
#[derive(Clone)]
pub enum Artwork {
    /// Loaded from a URL or file. The shell decides what may be loaded (the artwork allow-list
    /// is a rule in goosic-shell-support), never the kit.
    Image(ImageSource),
    /// A rectangular recording or video frame remains whole in the normal slot.
    /// This changes the picture fit, never control or row geometry.
    WholeImage(ImageSource),
    /// A two-colour gradient, for placeholders and previews.
    Gradient { from: Hsla, to: Hsla, angle: f32 },
    /// Nothing yet: a neutral tile.
    Empty,
}

impl Artwork {
    pub fn keep_whole(self) -> Self {
        match self {
            Self::Image(source) => Self::WholeImage(source),
            other => other,
        }
    }

    fn fit(&self) -> ObjectFit {
        if matches!(self, Self::WholeImage(_)) {
            ObjectFit::Contain
        } else {
            ObjectFit::Cover
        }
    }
}

/// A small glass card that leads back to something: a picture, two lines, and a cross to put it
/// away. The card and the cross are two controls, each with its own tab stop.
#[derive(IntoElement)]
pub struct ReturnChip {
    id: ElementId,
    title: SharedString,
    detail: SharedString,
    art: Artwork,
    on_click: OnClick,
    on_dismiss: OnClick,
}

impl ReturnChip {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        art: Artwork,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            detail: detail.into(),
            art,
            on_click: std::rc::Rc::new(on_click),
            on_dismiss: std::rc::Rc::new(on_dismiss),
        }
    }
}

impl RenderOnce for ReturnChip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let (touch, watch) = touched(&self.id, window, cx);
        let label = match self.detail.is_empty() {
            true => self.title.clone(),
            false => format!("{}. {}", self.title, self.detail).into(),
        };
        let line = |role: TextRole, words: SharedString| {
            text(role, &theme)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(words)
        };
        let dismiss = (self.id.clone(), "dismiss");
        let on_dismiss = self.on_dismiss;
        let on_click = self.on_click;
        div()
            .relative()
            .flex()
            .items_center()
            .gap(Space::XS)
            .pr(Space::S)
            .max_w_full()
            .rounded(Radius::POPOVER)
            .occlude()
            .child(glass_surface(Glass::Card, &theme))
            .child(
                div()
                    .id(self.id)
                    .role(Role::Button)
                    .aria_label(label)
                    .relative()
                    .flex()
                    .items_center()
                    .gap(Space::M)
                    .min_w_0()
                    .p(Space::S)
                    .rounded(Radius::POPOVER)
                    .cursor_pointer()
                    .track_focus(&focus)
                    .children(light(theme.colors.fill_hover, Radius::POPOVER, touch))
                    .child(watch)
                    .on_click(move |event, window, cx| on_click(event, window, cx))
                    .child(artwork(self.art, Size::ROW_ARTWORK, false, &theme))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(line(TextRole::Body, self.title))
                            .when(!self.detail.is_empty(), |words| {
                                words.child(line(TextRole::Secondary, self.detail))
                            }),
                    )
                    .when(ring, |chip| chip.child(focus_ring(&theme, Radius::POPOVER))),
            )
            .child(
                IconButton::new(dismiss, Icon::Close, "Stay with this queue")
                    .on_click(move |event, window, cx| on_dismiss(event, window, cx)),
            )
    }
}

/// The picture itself, `size` square, for screens that place one outside a card or a row.
pub fn artwork(art: Artwork, size: Pixels, round: bool, theme: &Theme) -> gpui::AnyElement {
    let radius = if round { size / 2. } else { Radius::ARTWORK };
    picture(art, (size, size), radius, theme)
}

/// What stands for a person: a picture, or an icon for somebody without one, such as the guest.
#[derive(Clone)]
pub enum Face {
    Picture(Artwork),
    Icon(Glyph),
}

impl Face {
    pub(crate) fn draw(self, name: &str, size: Pixels, theme: &Theme) -> gpui::AnyElement {
        match self {
            Self::Picture(art) => portrait(art, name, size, theme),
            Self::Icon(glyph) => div()
                .size(size)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.colors.fill_strong)
                .child(draw_glyph(glyph, size * 0.5, theme.colors.text_primary))
                .into_any_element(),
        }
    }
}

/// Someone's round picture, or the initial of their name until there is one.
fn portrait(art: Artwork, name: &str, size: Pixels, theme: &Theme) -> gpui::AnyElement {
    if !matches!(art, Artwork::Empty) {
        return artwork(art, size, true, theme);
    }
    div()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.colors.text_secondary.opacity(0.3))
        .child(
            text(TextRole::PlayerTitle, theme)
                .when(size > Size::AVATAR, |initial| {
                    initial.text_size(size * 0.38).line_height(size * 0.5)
                })
                .child(
                    name.chars()
                        .next()
                        .map(|first| first.to_uppercase().to_string())
                        .unwrap_or_default(),
                ),
        )
        .into_any_element()
}

/// The same at any size and corner, for a wide video, a small row or a page's large cover.
pub fn picture(
    art: Artwork,
    (width, height): (Pixels, Pixels),
    radius: Pixels,
    theme: &Theme,
) -> gpui::AnyElement {
    let fit = art.fit();
    match art {
        Artwork::Image(source) | Artwork::WholeImage(source) => img(source)
            .object_fit(fit)
            .w(width)
            .h(height)
            .rounded(radius)
            .flex_none()
            // Shown until the picture arrives, and kept if it never does.
            .bg(theme.colors.fill)
            .into_any_element(),
        Artwork::Gradient { from, to, angle } => div()
            .w(width)
            .h(height)
            .rounded(radius)
            .flex_none()
            .bg(gpui::linear_gradient(
                angle,
                gpui::linear_color_stop(from, 0.),
                gpui::linear_color_stop(to, 1.),
            ))
            .into_any_element(),
        Artwork::Empty => div()
            .w(width)
            .h(height)
            .rounded(radius)
            .flex_none()
            .bg(theme.colors.fill)
            .into_any_element(),
    }
}

/// Text that opens a page, such as the artist under an album's title. It takes the size and
/// weight of the text around it.
#[derive(IntoElement)]
pub struct TextLink {
    id: ElementId,
    text: SharedString,
    on_click: OnClick,
}

impl TextLink {
    pub fn new(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            on_click: Rc::new(on_click),
        }
    }
}

impl RenderOnce for TextLink {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let on_click = self.on_click;
        div()
            .id(self.id)
            .role(Role::Link)
            .aria_label(self.text.clone())
            .relative()
            .cursor_pointer()
            .track_focus(&focus)
            .on_click(move |event, window, cx| on_click(event, window, cx))
            .hover(|link| link.opacity(0.7))
            .child(div().truncate().child(self.text))
            .when(ring, |link| link.child(focus_ring(&theme, Radius::CONTROL)))
    }
}

/// An album, playlist, song or artist on a shelf: artwork over a title and a subtitle.
#[derive(IntoElement)]
pub struct Card {
    id: ElementId,
    title: SharedString,
    subtitle: Option<SharedString>,
    art: Artwork,
    round: bool,
    size: Pixels,
    width: Pixels,
    position: Option<(usize, usize)>,
    badge: Option<Icon>,
    on_click: Option<OnClick>,
    later: Option<(bool, OnClick)>,
}

impl Card {
    /// `title` is the accessible name; the subtitle is read after it.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, art: Artwork) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            art,
            round: false,
            size: Size::CARD,
            width: Size::CARD,
            position: None,
            badge: None,
            on_click: None,
            later: None,
        }
    }

    /// Whether it is kept in Listen Later, and what a press on the clock over its cover does.
    pub fn later(
        mut self,
        saved: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.later = Some((saved, Rc::new(on_click)));
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Artists are round, in cards and in rows.
    pub fn round(mut self, round: bool) -> Self {
        self.round = round;
        self
    }

    /// How tall a card of the usual size is.
    pub fn height(subtitle: bool, theme: &Theme) -> Pixels {
        let line = |role| Space::CARD_STACK_GAP + theme.text(role).line_height;
        let mut height = Size::CARD + line(TextRole::CardTitle);
        if subtitle {
            height += line(TextRole::CardSubtitle);
        }
        height
    }

    pub fn size(mut self, size: Pixels) -> Self {
        (self.size, self.width) = (size, size);
        self
    }

    /// A music video, in its picture's own shape.
    pub fn wide(mut self) -> Self {
        self.width = Size::VIDEO_CARD_WIDTH;
        self
    }

    /// What a click does, shown on the cover under the pointer: Play, or a chevron.
    pub fn badge(mut self, icon: Icon) -> Self {
        self.badge = Some(icon);
        self
    }

    /// Where it sits on its shelf, one-based, and how many the shelf has loaded.
    pub fn position(mut self, index: usize, of: usize) -> Self {
        self.position = Some((index, of));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Card {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let on_click = self.on_click;
        let interactive = on_click.is_some();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let (touch, watch) = touched(&self.id, window, cx);
        let touch = if interactive {
            touch
        } else {
            Touched::default()
        };
        // The Mac shrinks the whole card; a cover this large needs less to say as much.
        let scale = touch.scale(0.96);
        // White on a dark disc in either theme, as over a song's artwork: a cover can be any colour,
        // and the page's own fill is too light to be seen on one.
        let disc = gpui::black().opacity(if theme.reduce_transparency { 1. } else { 0.55 });
        let badge = self
            .badge
            .filter(|_| touch.hover > 0. && !self.round)
            .map(|which| {
                div()
                    .absolute()
                    .right(Space::S)
                    .bottom(Space::S)
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .opacity(touch.hover)
                    .bg(disc)
                    .border_1()
                    .border_color(gpui::white().opacity(0.14))
                    .child(pressed_glyph(
                        which,
                        px(18.),
                        gpui::white(),
                        0.7 + 0.3 * touch.hover,
                        1.,
                    ))
            });
        let later = self
            .later
            .filter(|_| touch.hover > 0.)
            .map(|(saved, press)| {
                div()
                    .absolute()
                    .right(Space::S)
                    .top(Space::S)
                    .rounded_full()
                    .opacity(touch.hover)
                    .bg(disc)
                    .child(crate::track_row::later_button(
                        (self.id.clone(), "later"),
                        saved,
                        gpui::white(),
                        press,
                    ))
            });
        div()
            .id(self.id)
            .debug_selector(|| "catalog-card".to_owned())
            .role(Role::ListItem)
            .aria_label(self.title.clone())
            .relative()
            .when_some(self.subtitle.clone(), |card, subtitle| {
                card.aria_description(subtitle)
            })
            .when_some(self.position, |card, (index, of)| {
                card.aria_position_in_set(index).aria_size_of_set(of)
            })
            .flex()
            .flex_col()
            .flex_none()
            .w(self.width)
            .when(interactive, |card| {
                card.cursor_pointer().track_focus(&focus)
            })
            .when_some(on_click, |card, handler| {
                card.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when(interactive && ring, |card| {
                // The ring wraps the artwork, which is what a card looks like it is.
                let radius = if self.round {
                    self.size / 2.
                } else {
                    Radius::ARTWORK
                };
                card.child(
                    focus_ring(&theme, radius)
                        .bottom_auto()
                        .h(self.size + RING * 2.),
                )
            })
            .child(watch)
            .child(
                div()
                    .relative()
                    .w(self.width)
                    .h(self.size)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(picture(
                        self.art,
                        (self.width * scale, self.size * scale),
                        if self.round {
                            self.size / 2.
                        } else {
                            Radius::ARTWORK
                        },
                        &theme,
                    ))
                    .children(badge)
                    .children(later),
            )
            .child(
                text(TextRole::CardTitle, &theme)
                    .pt(Space::CARD_STACK_GAP)
                    .truncate()
                    .when(self.round, |title| title.text_center())
                    .child(self.title),
            )
            .when_some(self.subtitle, |card, subtitle| {
                card.child(
                    text(TextRole::CardSubtitle, &theme)
                        .pt(Space::CARD_STACK_GAP)
                        .truncate()
                        .when(self.round, |line| line.text_center())
                        .child(subtitle),
                )
            })
    }
}

/// A titled, horizontally scrolling row of cards, as on Home.
#[derive(IntoElement)]
pub struct Shelf {
    id: ElementId,
    title: SharedString,
    /// "100+" rather than a number when the shelf has more than it loaded.
    count_text: Option<SharedString>,
    insets: (Pixels, Pixels),
    place: usize,
    items: Vec<gpui::AnyElement>,
    track: Option<ScrollHandle>,
    /// Room for the cards before and after `items`, when only those near the window are built.
    unbuilt: (Pixels, Pixels),
    /// The rendered width of one uniform card plus its gap, for arrow paging.
    stride: Pixels,
    height: Pixels,
    resting: Option<Pixels>,
}

impl Shelf {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            count_text: None,
            insets: (px(0.), px(0.)),
            place: 0,
            items: Vec::new(),
            track: None,
            unbuilt: (px(0.), px(0.)),
            stride: Size::CARD + Space::CARD_GAP,
            height: px(0.),
            resting: None,
        }
    }

    /// Share a handle to read how far it has scrolled. Without one the shelf keeps its own.
    pub fn track(mut self, handle: ScrollHandle) -> Self {
        self.track = Some(handle);
        self
    }

    /// `items` are only the cards near the window; the others would take this much room before
    /// and after them. `height` is that of a card, so the shelf's own stays as they change.
    pub fn unbuilt(mut self, before: Pixels, after: Pixels, height: Pixels) -> Self {
        self.unbuilt = (before, after);
        self.height = height;
        self
    }

    /// A compact uniform shelf must move exactly three of its own cards, not
    /// three cards of the standard size.
    pub fn stride(mut self, stride: Pixels) -> Self {
        self.stride = stride.max(px(1.));
        self
    }

    /// Far from the window: only the room it takes, `height`. Its arrival goes on meanwhile, so
    /// it does not arrive again when it is reached.
    pub fn resting(mut self, height: Pixels) -> Self {
        self.resting = Some(height);
        self
    }

    /// How tall a shelf of cards is.
    pub fn height(card: Pixels, theme: &Theme) -> Pixels {
        let title = theme
            .text(TextRole::ShelfTitle)
            .line_height
            .max(SHELF_ARROW);
        title + Space::SHELF_TITLE_GAP + card + RING * 4.
    }

    /// Shown beside the title. A partial list must say so ("100+"); the shell decides the text.
    pub fn count_text(mut self, text: impl Into<SharedString>) -> Self {
        self.count_text = Some(text.into());
        self
    }

    /// How far down the page it is, which it arrives in the order of.
    pub fn place(mut self, place: usize) -> Self {
        self.place = place;
        self
    }

    /// Space before the first card and after the last. The cards still scroll through it, so a
    /// shelf as wide as the window slides beneath the sidebar's glass.
    pub fn insets(mut self, left: Pixels, right: Pixels) -> Self {
        self.insets = (left, right);
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.items
            .extend(items.into_iter().map(IntoElement::into_any_element));
        self
    }
}

/// Room for cards that are not built, less the gap that follows or precedes it.
fn unbuilt(width: Pixels, height: Pixels) -> Option<impl IntoElement> {
    let room = width - Space::CARD_GAP;
    (width > px(0.)).then(|| div().flex_none().w(room).h(height))
}

/// How many cards a shelf's arrow moves by.
const ARROW_CARDS: f32 = 3.;

/// Where an arrow scrolls a shelf to: `cards` on (or back, when negative), kept inside the shelf.
/// Offsets are zero at the start and negative after it, as GPUI's are.
fn arrow_offset(offset: Pixels, max: Pixels, cards: f32, stride: Pixels) -> Pixels {
    (offset - stride * cards).clamp(-max.max(px(0.)), px(0.))
}

impl RenderOnce for Shelf {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let heading_id = ElementId::Name(format!("{}-heading", self.title).into());
        let handle = match self.track.clone() {
            Some(handle) => handle,
            None => window
                .use_keyed_state((self.id.clone(), "scroll"), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone(),
        };
        // Where an arrow is taking it: from, to and since when. Scrolling it by hand ends that.
        let course = window.use_keyed_state((self.id.clone(), "course"), cx, |_, _| {
            None::<(Pixels, Pixels, Instant, Pixels)>
        });
        if let Some((from, to, since, stride)) = *course.read(cx) {
            if stride != self.stride {
                // Don't complete a scroll animation calibrated to the old density.
                course.update(cx, |course, _| *course = None);
            } else {
                let part = Motion::Shelf
                    .progress(since.elapsed())
                    .filter(|_| !theme.reduce_motion);
                let x = from + (to - from) * part.unwrap_or(1.);
                handle.set_offset(point(x, handle.offset().y));
                match part {
                    Some(_) => window.request_animation_frame(),
                    None => course.update(cx, |course, _| *course = None),
                }
            }
        }
        let arrival = motion::appear_after(
            (self.id.clone(), "arrival"),
            Motion::PageArrival,
            motion::arrival_delay(self.place),
            window,
            cx,
        );
        if let Some(height) = self.resting {
            return div().h(height);
        }
        let (offset, max) = (handle.offset().x, handle.max_offset().x);
        let stride = self.stride;
        let arrow = |name: &'static str, icon: Icon, cards: f32, at_end: bool| {
            let (handle, course) = (handle.clone(), course.clone());
            IconButton::new(
                (self.id.clone(), name),
                icon,
                format!("{name} in {}", self.title),
            )
            .style(ButtonStyle::Glass)
            .shelf_arrow()
            .disabled(at_end)
            .on_click(move |_, _, cx| {
                let now = handle.offset().x;
                course.update(cx, |course, cx| {
                    // Pressed again on the way, it goes on from where it was going.
                    let from = course.map_or(now, |(_, to, _, _)| to);
                    let to = arrow_offset(from, handle.max_offset().x, cards, stride);
                    *course = Some((now, to, Instant::now(), stride));
                    cx.notify();
                });
            })
        };
        let several = self.items.len() > 1 || self.unbuilt != (px(0.), px(0.));
        let arrows = several.then(|| {
            div()
                .flex()
                .flex_none()
                .gap(Space::S)
                .child(arrow(
                    "Previous items",
                    Icon::Back,
                    -ARROW_CARDS,
                    offset >= px(0.),
                ))
                .child(arrow(
                    "More items",
                    Icon::Forward,
                    ARROW_CARDS,
                    // Not measured yet on the first frame, when there is still more to see.
                    max > px(0.) && offset <= -max,
                ))
        });
        div()
            .flex()
            .flex_col()
            .gap(Space::SHELF_TITLE_GAP)
            .child(
                div()
                    .relative()
                    .top(ARRIVAL_HEADING_RISE * (1. - arrival))
                    .opacity(arrival)
                    .flex()
                    .items_center()
                    .gap(Space::S)
                    .pl(self.insets.0)
                    .pr(self.insets.1)
                    .child(
                        text(TextRole::ShelfTitle, &theme)
                            .id(heading_id)
                            .role(Role::Heading)
                            .aria_level(2)
                            .aria_label(self.title.clone())
                            .truncate()
                            .child(self.title.clone()),
                    )
                    .when_some(self.count_text, |row, count| {
                        row.child(text(TextRole::Secondary, &theme).child(count))
                    })
                    .child(div().flex_1())
                    .children(arrows),
            )
            .child(
                div()
                    .id(self.id.clone())
                    .role(Role::List)
                    .aria_label(self.title.clone())
                    .track_scroll(&handle)
                    .on_scroll(move |_, _, cx| course.update(cx, |course, _| *course = None))
                    .relative()
                    .top(ARRIVAL_ITEM_RISE * (1. - arrival))
                    .opacity(arrival)
                    .flex()
                    .gap(Space::CARD_GAP)
                    .pl(self.insets.0)
                    .pr(self.insets.1)
                    // Room for the focus ring, which a scroller would otherwise clip.
                    .py(RING * 2.)
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .children(unbuilt(self.unbuilt.0, self.height))
                    .children(self.items)
                    .children(unbuilt(self.unbuilt.1, self.height)),
            )
    }
}

/// A mood or genre: its name beside a stripe of its own colour, on a neutral tile.
#[derive(IntoElement)]
pub struct Tile {
    id: ElementId,
    title: SharedString,
    stripe: Option<Hsla>,
    on_click: Option<OnClick>,
}

impl Tile {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            stripe: None,
            on_click: None,
        }
    }

    /// The category's own colour; without one the stripe is neutral.
    pub fn stripe(mut self, color: Hsla) -> Self {
        self.stripe = Some(color);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Tile {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let hover = theme.colors.fill_strong;
        let (focus, ring) = focus_state(&self.id, window, cx);
        let id = self.id.clone();
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.title.clone())
            .relative()
            .w_full()
            .h(Size::TILE_HEIGHT)
            .rounded(Radius::CONTROL)
            .bg(theme.colors.fill)
            .when_some(self.on_click, |tile, handler| {
                tile.child(hover_fill(&id, Radius::CONTROL, hover))
                    .cursor_pointer()
                    .track_focus(&focus)
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .rounded(Radius::CONTROL)
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_none()
                            .w(Size::TILE_STRIPE)
                            .h_full()
                            .rounded_l(Radius::CONTROL)
                            .bg(self.stripe.unwrap_or(theme.colors.text_secondary)),
                    )
                    .child(
                        text(TextRole::Control, &theme)
                            .flex_1()
                            .min_w_0()
                            .px(Space::M)
                            .truncate()
                            .child(self.title),
                    ),
            )
            .when(ring, |tile| tile.child(focus_ring(&theme, Radius::CONTROL)))
    }
}

/// Puts an 18-point icon in the middle of a 48-point row, so icons stay on one axis when the
/// sidebar collapses to its rail.
const RAIL_ROW_PADDING: Pixels = px(9.);
/// An expanded entry's icon is centred 16.5 in and its text starts at 36, as in the Mac's sidebar.
const ENTRY_PADDING: Pixels = px(7.);
const ENTRY_ICON: Pixels = px(19.);
const ENTRY_GAP: Pixels = px(10.);

/// One line in a list: a song in a playlist, a sidebar entry, a search result.
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    title: SharedString,
    subtitle: Option<SharedString>,
    leading: Option<(Artwork, bool)>,
    artwork_size: Pixels,
    title_role: TextRole,
    subtitle_role: TextRole,
    icon: Option<Icon>,
    compact: bool,
    trailing: Option<SharedString>,
    trailing_icon: Option<Icon>,
    explicit: bool,
    thumbnail: Option<Artwork>,
    selected: bool,
    marked: Option<Marker>,
    position: Option<(usize, usize)>,
    song: bool,
    on_click: Option<OnClick>,
    later: Option<(bool, OnClick)>,
    actions: Vec<(Icon, SharedString, OnClick)>,
}

impl ListRow {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            leading: None,
            artwork_size: Size::ROW_ARTWORK,
            title_role: TextRole::Body,
            subtitle_role: TextRole::Secondary,
            icon: None,
            compact: false,
            trailing: None,
            trailing_icon: None,
            explicit: false,
            thumbnail: None,
            selected: false,
            marked: None,
            position: None,
            song: false,
            on_click: None,
            later: None,
            actions: Vec::new(),
        }
    }

    /// A button at the end of the row, for the pointer. The row's owner adds it while the pointer
    /// is there; the keyboard finds the same action in the row's menu.
    pub fn action(
        mut self,
        icon: Icon,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.actions.push((icon, label.into(), Rc::new(on_click)));
        self
    }

    /// Whether the song is kept in Listen Later, and what a press on its clock does.
    pub fn later(
        mut self,
        saved: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.later = Some((saved, Rc::new(on_click)));
        self
    }

    /// Pressing the row plays a song: Return does it too, and Space is left to the window, which
    /// pauses with it. Any other row is a button, which both press.
    pub fn song(mut self) -> Self {
        self.song = true;
        self
    }

    /// An empty line is no line, so the title stands in the middle of the row.
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into()).filter(|line: &SharedString| !line.is_empty());
        self
    }

    /// The list draws the fill that marks the selected entry, so that it slides from one to the
    /// next.
    pub fn marked(mut self, fill: &Marker) -> Self {
        self.marked = Some(fill.clone());
        self
    }

    /// Small artwork before the text; `round` for artists.
    pub fn artwork(mut self, art: Artwork, round: bool) -> Self {
        self.leading = Some((art, round));
        self
    }

    /// A quick pick: a larger picture than a list's, and a caption for the second line.
    pub fn pick(mut self) -> Self {
        self.artwork_size = Size::TRACK_COLUMN_ARTWORK;
        self.subtitle_role = TextRole::CardSubtitle;
        self
    }

    /// A row of Up Next, set smaller than a page's.
    pub fn small(mut self) -> Self {
        (self.title_role, self.subtitle_role) = (TextRole::CardTitle, TextRole::CardSubtitle);
        self
    }

    pub fn explicit(mut self, explicit: bool) -> Self {
        self.explicit = explicit;
        self
    }

    /// A mark at the end of the row, such as the speaker beside the playing song.
    pub fn trailing_icon(mut self, icon: Icon) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    /// An icon before the text, as a sidebar entry has.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A picture in an entry's icon's place, as a playlist's own cover in the sidebar.
    pub fn thumbnail(mut self, art: Artwork) -> Self {
        self.thumbnail = Some(art);
        self
    }

    /// Only the icon, larger to press and with the same accessible name, which becomes the
    /// tooltip: the sidebar's rail.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// Text at the end of the row, such as a duration.
    pub fn trailing(mut self, text: impl Into<SharedString>) -> Self {
        self.trailing = Some(text.into());
        self
    }

    /// The current page in the sidebar, or the playing song.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn position(mut self, index: usize, of: usize) -> Self {
        self.position = Some((index, of));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ListRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let hover = theme.colors.fill_hover;
        let on_click = self.on_click;
        let interactive = on_click.is_some();
        let song = self.song;
        let (focus, ring) = focus_state(&self.id, window, cx);
        let entry = self.icon.is_some() && !self.compact;
        let (height, radius) = if entry {
            (Size::SIDEBAR_ROW, Radius::SIDEBAR_ROW)
        } else if self.compact {
            (Size::RAIL_ENTRY, Size::RAIL_ENTRY / 2.)
        } else {
            (Size::ROW_HEIGHT, Radius::ROW)
        };
        let id = self.id.clone();
        let chosen = follow(
            (id.clone(), "chosen"),
            if self.selected && self.marked.is_none() {
                1.
            } else {
                0.
            },
            Motion::Hover,
            window,
            cx,
        );
        let actions: Vec<_> = self
            .actions
            .into_iter()
            .map(|(icon, label, press)| {
                let color = theme.colors.text_primary;
                crate::track_row::row_button((id.clone(), label.clone()), icon, label, color, press)
            })
            .collect();
        let group: SharedString = format!("list-row-{id:?}").into();
        let later = self.later.map(|(saved, press)| {
            let color = theme.colors.text_primary;
            div()
                .opacity(0.)
                .group_hover(group.clone(), |clock| clock.opacity(1.))
                .child(crate::track_row::later_button(
                    (id.clone(), "later"),
                    saved,
                    color,
                    press,
                ))
        });
        div()
            .id(self.id)
            .when(later.is_some(), |row| row.group(group))
            .role(Role::ListItem)
            .relative()
            .aria_label(self.title.clone())
            .aria_selected(self.selected)
            .when_some(self.subtitle.clone(), |row, subtitle| {
                row.aria_description(subtitle)
            })
            .when_some(self.position, |row, (index, of)| {
                row.aria_position_in_set(index).aria_size_of_set(of)
            })
            .flex()
            .items_center()
            .gap(if entry { ENTRY_GAP } else { Space::S })
            .min_h(height)
            .px(match (entry, self.compact) {
                (true, _) => ENTRY_PADDING,
                (_, true) => RAIL_ROW_PADDING,
                _ => Space::S,
            })
            .rounded(radius)
            .when(self.selected, |row| match &self.marked {
                Some(fill) => row.child(fill.here()),
                None => row,
            })
            .when(chosen > 0., |row| {
                row.bg(theme.colors.selection.opacity(chosen))
            })
            .when(self.compact, |row| row.tooltip(tooltip(self.title.clone())))
            .when(on_click.is_some(), |row| {
                row.child(hover_fill(&id, radius, hover))
                    .cursor_pointer()
                    .track_focus(&focus)
                    .when(song, |row| row.key_context(SONG))
            })
            .when(interactive && ring, |row| {
                row.child(focus_ring(&theme, radius))
            })
            .when_some(on_click, |row, handler| {
                row.on_click(move |event, window, cx| {
                    if !(song && is_space(event)) {
                        handler(event, window, cx);
                    }
                })
            })
            .when_some(self.icon, |row, which| {
                let size = if entry { ENTRY_ICON } else { px(18.) };
                row.child(match self.thumbnail {
                    Some(art @ (Artwork::Image(_) | Artwork::WholeImage(_))) => {
                        picture(art, (size, size), px(4.), &theme).into_any_element()
                    }
                    _ => draw_glyph(which.into(), size, theme.colors.text_primary),
                })
            })
            .when_some(self.leading, |row, (art, round)| {
                row.child(artwork(art, self.artwork_size, round, &theme))
            })
            .when(!self.compact, |row| {
                row.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(
                                    text(self.title_role, &theme)
                                        .min_w_0()
                                        .when(self.selected, |title| {
                                            title.font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .truncate()
                                        .child(self.title),
                                )
                                .when(self.explicit, |line| {
                                    let colors = &theme.colors;
                                    line.child(crate::track_row::explicit_badge(
                                        colors.text_secondary,
                                        colors.background,
                                    ))
                                }),
                        )
                        .when_some(self.subtitle, |column, subtitle| {
                            column
                                .child(text(self.subtitle_role, &theme).truncate().child(subtitle))
                        }),
                )
            })
            .children(later)
            .children((!actions.is_empty()).then(|| div().flex().flex_none().children(actions)))
            .when_some(self.trailing, |row, trailing| {
                let role = if self.title_role == TextRole::Body {
                    TextRole::Secondary
                } else {
                    TextRole::CardSubtitle
                };
                row.child(text(role, &theme).child(trailing))
            })
            .when_some(self.trailing_icon, |row, which| {
                row.child(draw_glyph(which.into(), px(14.), theme.colors.text_primary))
            })
    }
}

/// One of the people to choose from: a large round picture over a name and a line about them.
#[derive(IntoElement)]
pub struct Person {
    id: ElementId,
    name: SharedString,
    detail: SharedString,
    face: Face,
    current: bool,
    disabled: bool,
    on_click: Option<OnClick>,
}

impl Person {
    /// How large the picture is drawn, for the size to ask for.
    pub const PICTURE: Pixels = px(88.);
    const WIDTH: Pixels = px(116.);

    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, face: Face) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            detail: SharedString::default(),
            face,
            current: false,
            disabled: false,
            on_click: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Rings the picture of the one in use.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Person {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let id = self.id.clone();
        let name = self.name.clone();
        let gap = px(3.);
        div()
            .id(self.id)
            .debug_selector(move || format!("person-{name}"))
            .role(Role::Button)
            .aria_label(self.name.clone())
            .aria_selected(self.current)
            .relative()
            .flex_none()
            .w(Self::WIDTH)
            .p(Space::S)
            .flex()
            .flex_col()
            .items_center()
            .gap(Space::XS)
            .rounded(Radius::POPOVER)
            .when(!self.detail.is_empty(), |tile| {
                tile.aria_description(self.detail.clone())
            })
            .when(ring, |tile| tile.child(focus_ring(&theme, Radius::POPOVER)))
            .map(|tile| {
                if self.disabled {
                    return tile.aria_disabled(true).opacity(0.4);
                }
                tile.track_focus(&focus)
                    .cursor_pointer()
                    .child(hover_fill(&id, Radius::POPOVER, theme.colors.fill_hover))
                    .when_some(self.on_click, |tile, handler| {
                        tile.on_click(move |event, window, cx| handler(event, window, cx))
                    })
            })
            .child(
                div()
                    .relative()
                    .m(gap * 2.)
                    .child(self.face.draw(&self.name, Self::PICTURE, &theme))
                    .when(self.current, |face| {
                        face.child(
                            div()
                                .absolute()
                                .top(-gap * 2.)
                                .left(-gap * 2.)
                                .right(-gap * 2.)
                                .bottom(-gap * 2.)
                                .rounded_full()
                                .border(gap)
                                .border_color(theme.colors.accent),
                        )
                    }),
            )
            .child(
                text(TextRole::Control, &theme)
                    .max_w_full()
                    .truncate()
                    .child(self.name),
            )
            // Kept when it says nothing, so every picture sits as high.
            .child(
                text(TextRole::Secondary, &theme)
                    .min_h(theme.text(TextRole::Secondary).line_height)
                    .child(self.detail),
            )
    }
}

/// The account at the foot of an expanded sidebar: a round picture, or the name's initial until
/// there is one, the name over what state it is in, and the mark of a menu that opens upwards.
#[derive(IntoElement)]
pub struct AccountRow {
    id: ElementId,
    name: SharedString,
    detail: SharedString,
    badged: bool,
    picture: Option<Artwork>,
    on_click: Option<OnClick>,
}

impl AccountRow {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            detail: detail.into(),
            badged: false,
            picture: None,
            on_click: None,
        }
    }

    /// Draws the detail as a badge, for something the account has rather than its state.
    pub fn badged(mut self, badged: bool) -> Self {
        self.badged = badged;
        self
    }

    pub fn picture(mut self, picture: Artwork) -> Self {
        self.picture = Some(picture);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for AccountRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let hover = theme.colors.fill_hover;
        let id = self.id.clone();
        // Without one it only names the account, as in Settings.
        let opens = self.on_click.is_some();
        let picture = portrait(
            self.picture.unwrap_or(Artwork::Empty),
            &self.name,
            Size::AVATAR,
            &theme,
        );
        div()
            .id(self.id)
            .when(opens, |row| row.role(Role::Button))
            .aria_label(format!("Account: {}", self.name))
            .aria_description(self.detail.clone())
            .relative()
            .flex()
            .items_center()
            .gap(Space::S + Space::XXS)
            .px(Space::S + Space::XXS)
            .py(Space::S)
            .rounded(Radius::ROW)
            .when(opens, |row| {
                row.child(hover_fill(&id, Radius::ROW, hover))
                    .cursor_pointer()
                    .track_focus(&focus)
            })
            .when(ring, |row| row.child(focus_ring(&theme, Radius::ROW)))
            .when_some(self.on_click, |row, handler| {
                row.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(picture)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        text(TextRole::SidebarAccount, &theme)
                            .truncate()
                            .child(self.name),
                    )
                    .when(!self.detail.is_empty(), |lines| {
                        let line = text(TextRole::CardSubtitle, &theme).truncate();
                        lines.child(if self.badged {
                            // As wide as its word, filled with the accent.
                            div().flex().child(
                                line.px(Space::S)
                                    .rounded_full()
                                    .bg(theme.colors.accent)
                                    .text_color(theme.colors.on_accent)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(self.detail),
                            )
                        } else {
                            div().child(line.child(self.detail))
                        })
                    }),
            )
            .when(opens, |row| {
                row.child(draw_glyph(
                    Icon::ChevronUpDown.into(),
                    px(12.),
                    theme.colors.text_tertiary,
                ))
            })
    }
}

/// A page title or a section heading, exposed as a heading at `level`.
#[derive(IntoElement)]
pub struct Heading {
    id: ElementId,
    text: SharedString,
    level: usize,
}

impl Heading {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>, level: usize) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            level: level.clamp(1, 6),
        }
    }
}

impl RenderOnce for Heading {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let role = if self.level == 1 {
            TextRole::PageTitle
        } else {
            TextRole::ShelfTitle
        };
        text(role, &theme)
            .id(self.id)
            .role(Role::Heading)
            .aria_level(self.level)
            .aria_label(self.text.clone())
            .child(self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_track_art_fits_the_fixed_player_slot_without_changing_square_default() {
        let square = Artwork::Image("synthetic.png".into());
        assert!(matches!(square.fit(), ObjectFit::Cover));
        let whole = square.keep_whole();
        assert!(matches!(whole.fit(), ObjectFit::Contain));
        let slot = gpui::Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(40.), px(40.)));
        let wide = whole.fit().get_bounds(
            slot,
            gpui::size(gpui::DevicePixels(640), gpui::DevicePixels(360)),
        );
        assert_eq!(wide.size, gpui::size(px(40.), px(22.5)));
        assert_eq!(wide.origin, gpui::point(px(0.), px(8.75)));
        let tall = whole.fit().get_bounds(
            slot,
            gpui::size(gpui::DevicePixels(360), gpui::DevicePixels(640)),
        );
        assert_eq!(tall.size, gpui::size(px(22.5), px(40.)));
        assert_eq!(tall.origin, gpui::point(px(8.75), px(0.)));
        let square = whole.fit().get_bounds(
            slot,
            gpui::size(gpui::DevicePixels(512), gpui::DevicePixels(512)),
        );
        assert_eq!(square, slot);
        assert!(matches!(Artwork::Empty.keep_whole(), Artwork::Empty));
    }

    #[test]
    fn a_shelf_arrow_moves_three_cards_and_stops_at_the_ends() {
        let step = px(3. * 174.);
        assert_eq!(arrow_offset(px(0.), px(2000.), 3., px(174.)), -step);
        assert_eq!(arrow_offset(-step, px(2000.), -3., px(174.)), px(0.));
        assert_eq!(
            arrow_offset(px(-1900.), px(2000.), 3., px(174.)),
            px(-2000.)
        );
        assert_eq!(arrow_offset(px(0.), px(0.), 3., px(174.)), px(0.));
    }

    #[test]
    fn arrows_step_a_slider_and_clamp_at_the_ends() {
        assert_eq!(step_value(0.5, 0.1, "right"), Some(0.6));
        assert_eq!(step_value(0.5, 0.1, "up"), Some(0.6));
        assert_eq!(step_value(0.5, 0.1, "left"), Some(0.4));
        assert_eq!(step_value(0.5, 0.1, "down"), Some(0.4));
        assert_eq!(step_value(0.95, 0.1, "right"), Some(1.));
        assert_eq!(step_value(1., 0.1, "right"), None);
        assert_eq!(step_value(0., 0.1, "left"), None);
        assert_eq!(step_value(0.5, 0.1, "a"), None);
    }

    #[gpui::test]
    fn control_arrows_step_once_and_leave_modified_arrows_to_the_window(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::cell::RefCell;

        #[derive(Default)]
        struct Heard {
            volume: Vec<f32>,
            seek: Vec<f64>,
            window: Vec<gpui::Keystroke>,
        }

        struct Controls {
            focus: FocusHandle,
            heard: Rc<RefCell<Heard>>,
        }

        impl Render for Controls {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let (volume, seek, window) =
                    (self.heard.clone(), self.heard.clone(), self.heard.clone());
                crate::focus_navigation(div().id("fixture").track_focus(&self.focus))
                    .size_full()
                    .flex()
                    .flex_col()
                    .on_key_down(move |event, _, _| {
                        window.borrow_mut().window.push(event.keystroke.clone());
                    })
                    .child(
                        Slider::new("fixture-volume", "Volume", 0.5)
                            .step(0.1)
                            .on_change(move |value, _, _| volume.borrow_mut().volume.push(value)),
                    )
                    .child(
                        crate::Timeline::new("fixture-timeline", 60., 180., |v| format!("{v:.0}s"))
                            .on_seek(move |position, _, _| seek.borrow_mut().seek.push(position)),
                    )
            }
        }

        let heard = Rc::new(RefCell::new(Heard::default()));
        let (_, cx) = cx.add_window_view({
            let heard = heard.clone();
            move |window, cx| {
                crate::init(cx);
                let mut theme = Theme::new(false);
                theme.reduce_motion = true;
                cx.set_global(theme);
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                Controls { focus, heard }
            }
        });
        cx.run_until_parked();
        let focus_next = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| window.focus_next(cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.focused(cx))
                .expect("focusable control")
        };
        let slider = focus_next(cx);
        cx.simulate_keystrokes("right ctrl-right cmd-left shift-left alt-left ctrl-up cmd-down");
        cx.run_until_parked();
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            Some(slider.clone())
        );
        {
            let heard = heard.borrow();
            assert_eq!(heard.volume, [0.6]);
            assert!(heard.seek.is_empty());
            assert_eq!(heard.window.len(), 6);
            assert!(heard.window.iter().all(|key| key.modifiers.modified()));
            assert!(heard.window[0].modifiers.control && heard.window[1].modifiers.platform);
        }

        let timeline = focus_next(cx);
        assert_ne!(timeline, slider);
        cx.simulate_keystrokes("left ctrl-right cmd-left shift-left alt-left");
        cx.run_until_parked();
        assert_eq!(cx.update(|window, cx| window.focused(cx)), Some(timeline));
        let heard = heard.borrow();
        assert_eq!(heard.volume, [0.6]);
        assert_eq!(heard.seek, [50.]);
        assert_eq!(heard.window.len(), 10);
        assert!(heard.window.iter().all(|key| key.modifiers.modified()));
    }

    #[test]
    fn the_ring_is_stronger_under_increased_contrast() {
        let mut theme = Theme::new(true);
        let normal = ring_color(&theme).a;
        theme.increase_contrast = true;
        assert!(ring_color(&theme).a > normal);
        assert!((ring_color(&theme).a - 1.).abs() < f32::EPSILON);
    }
}

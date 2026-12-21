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

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, img, prelude::*, px, AccessibleAction, App, Bounds, ClickEvent, ElementId,
    FocusHandle, FontWeight, Hsla, ImageSource, MouseButton, MouseDownEvent, Pixels, Role,
    SharedString, Toggled, Window,
};

use crate::glass::glass_surface;
use crate::tokens::{Glass, Radius, Size, Space, TextRole, Theme};

/// What a click does. Shared so a component can hand it to more than one element.
pub type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// What a value change does: a slider's new position, a switch's new state.
pub type OnChange<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

pub(crate) fn text(role: TextRole, theme: &Theme) -> gpui::Div {
    let style = theme.text(role);
    div()
        .text_size(style.size)
        .line_height(style.line_height)
        .font_weight(style.weight)
        .text_color(style.color)
}

// ── Keyboard focus ──────────────────────────────────────────────────────────────────────────

/// How far the ring sits outside the control, and how thick it is.
const RING: Pixels = px(2.);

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

// ── Buttons ─────────────────────────────────────────────────────────────────────────────────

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
    icon: Option<SharedString>,
    style: ButtonStyle,
    disabled: bool,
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
            disabled: false,
            on_click: None,
        }
    }

    /// A symbol drawn before the label, as text (an SF Symbols-style glyph or an emoji) until
    /// the kit's icon set lands in phase 1.
    pub fn icon(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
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
        let mut button = div()
            .id(self.id)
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
            .rounded(Radius::CONTROL)
            .text_color(fg)
            .when_some(fill, |button, fill| button.bg(fill));
        if self.style == ButtonStyle::Glass {
            button = button.child(glass_surface(Glass::Control, &theme));
        }
        if self.disabled {
            return button
                .aria_disabled(true)
                .opacity(0.4)
                .child(label_row(self.icon, self.label, &theme, fg));
        }
        let on_click = self.on_click;
        button
            .cursor_pointer()
            .track_focus(&focus)
            .hover(move |style| style.bg(hover))
            .when_some(on_click, |button, handler| {
                button.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(label_row(self.icon, self.label, &theme, fg))
            .when(ring, |button| {
                button.child(focus_ring(&theme, Radius::CONTROL))
            })
    }
}

/// The label takes the button's foreground, not the role's colour: a primary button's text sits on
/// the accent.
fn label_row(
    icon: Option<SharedString>,
    label: SharedString,
    theme: &Theme,
    color: Hsla,
) -> gpui::Div {
    text(TextRole::Control, theme)
        .text_color(color)
        .relative()
        .flex()
        .items_center()
        .gap(Space::XS)
        .when_some(icon, |row, icon| row.child(icon))
        .child(label)
}

/// A button that shows only an icon. Its accessible name is required and becomes its tooltip.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: SharedString,
    label: SharedString,
    size: Pixels,
    style: ButtonStyle,
    selected: Option<bool>,
    disabled: bool,
    on_click: Option<OnClick>,
}

impl IconButton {
    pub fn new(
        id: impl Into<ElementId>,
        icon: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            label: label.into(),
            size: Size::CONTROL_HEIGHT,
            style: ButtonStyle::Plain,
            selected: None,
            disabled: false,
            on_click: None,
        }
    }

    /// The square it occupies; never below the minimum hit target.
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size.max(Size::MIN_HIT_TARGET);
        self
    }

    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.style = style;
        self
    }

    /// For a toggle such as Like or Shuffle: announced as pressed or not.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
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
        let selected = self.selected == Some(true);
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
            .text_size(self.size * 0.5)
            .text_color(if selected {
                theme.colors.accent
            } else {
                theme.colors.text_primary
            });
        if self.style == ButtonStyle::Glass {
            button = button.child(glass_surface(Glass::Control, &theme));
        }
        let icon = div().relative().child(self.icon);
        if self.disabled {
            return button.aria_disabled(true).opacity(0.4).child(icon);
        }
        let on_click = self.on_click;
        button
            .cursor_pointer()
            .track_focus(&focus)
            .hover(move |style| style.bg(hover))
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
    on_change: Option<OnChange<bool>>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            on_change: None,
        }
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
        let track = if on {
            theme.colors.accent
        } else {
            theme.colors.fill_strong
        };
        let knob = div()
            .absolute()
            .top(px(2.))
            .left(if on { px(20.) } else { px(2.) })
            .size(px(18.))
            .rounded_full()
            // On the accent the knob takes the colour that reads on it: black on a white track.
            .bg(if on {
                theme.colors.on_accent
            } else {
                gpui::white()
            })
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
            .child(text(TextRole::Body, &theme).child(self.label))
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
        let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::new(Cell::new(None));
        let measured = bounds.clone();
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
            .child(
                canvas(move |b, _, _| measured.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            );

        let on_change = self.on_change;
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
            let from_pointer = {
                let handler = handler.clone();
                move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                    if let Some(b) = bounds.get() {
                        let x = f32::from(event.position.x - b.origin.x);
                        let width = f32::from(b.size.width).max(1.);
                        handler((x / width).clamp(0., 1.), window, cx);
                    }
                }
            };
            let up = handler.clone();
            let keys = handler.clone();
            let down = handler;
            slider = slider
                .cursor_pointer()
                .on_key_down(move |event, window, cx| {
                    if let Some(next) = step_value(value, step, event.keystroke.key.as_str()) {
                        keys(next, window, cx);
                        cx.stop_propagation();
                    }
                })
                .on_mouse_down(MouseButton::Left, from_pointer)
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
    /// A two-colour gradient, for placeholders and previews.
    Gradient { from: Hsla, to: Hsla, angle: f32 },
    /// Nothing yet: a neutral tile.
    Empty,
}

fn artwork(art: Artwork, size: Pixels, round: bool, theme: &Theme) -> gpui::AnyElement {
    let radius = if round { size / 2. } else { Radius::ARTWORK };
    match art {
        Artwork::Image(source) => img(source)
            .size(size)
            .rounded(radius)
            .flex_none()
            .into_any_element(),
        Artwork::Gradient { from, to, angle } => div()
            .size(size)
            .rounded(radius)
            .flex_none()
            .bg(gpui::linear_gradient(
                angle,
                gpui::linear_color_stop(from, 0.),
                gpui::linear_color_stop(to, 1.),
            ))
            .into_any_element(),
        Artwork::Empty => div()
            .size(size)
            .rounded(radius)
            .flex_none()
            .bg(theme.colors.fill)
            .into_any_element(),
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
    position: Option<(usize, usize)>,
    on_click: Option<OnClick>,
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
            position: None,
            on_click: None,
        }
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

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = size;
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
        div()
            .id(self.id)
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
            .w(self.size)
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
            .child(artwork(self.art, self.size, self.round, &theme))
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
    items: Vec<gpui::AnyElement>,
}

impl Shelf {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            count_text: None,
            items: Vec::new(),
        }
    }

    /// Shown beside the title. A partial list must say so ("100+"); the shell decides the text.
    pub fn count_text(mut self, text: impl Into<SharedString>) -> Self {
        self.count_text = Some(text.into());
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.items
            .extend(items.into_iter().map(IntoElement::into_any_element));
        self
    }
}

impl RenderOnce for Shelf {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let heading_id = ElementId::Name(format!("{}-heading", self.title).into());
        div()
            .flex()
            .flex_col()
            .gap(Space::SHELF_TITLE_GAP)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(Space::S)
                    .child(
                        text(TextRole::ShelfTitle, &theme)
                            .id(heading_id)
                            .role(Role::Heading)
                            .aria_level(2)
                            .aria_label(self.title.clone())
                            .child(self.title.clone()),
                    )
                    .when_some(self.count_text, |row, count| {
                        row.child(text(TextRole::Secondary, &theme).child(count))
                    }),
            )
            .child(
                div()
                    .id(self.id)
                    .role(Role::List)
                    .aria_label(self.title)
                    .flex()
                    .gap(Space::CARD_GAP)
                    .overflow_x_scroll()
                    .children(self.items),
            )
    }
}

/// One line in a list: a song in a playlist, a sidebar entry, a search result.
#[derive(IntoElement)]
pub struct ListRow {
    id: ElementId,
    title: SharedString,
    subtitle: Option<SharedString>,
    leading: Option<(Artwork, bool)>,
    trailing: Option<SharedString>,
    selected: bool,
    position: Option<(usize, usize)>,
    on_click: Option<OnClick>,
}

impl ListRow {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            leading: None,
            trailing: None,
            selected: false,
            position: None,
            on_click: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Small artwork before the text; `round` for artists.
    pub fn artwork(mut self, art: Artwork, round: bool) -> Self {
        self.leading = Some((art, round));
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
        let (focus, ring) = focus_state(&self.id, window, cx);
        div()
            .id(self.id)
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
            .gap(Space::S)
            .min_h(Size::ROW_HEIGHT)
            .px(Space::S)
            .rounded(Radius::ROW)
            .when(self.selected, |row| row.bg(theme.colors.selection))
            .when(on_click.is_some(), |row| {
                row.cursor_pointer()
                    .track_focus(&focus)
                    .hover(move |style| style.bg(hover))
            })
            .when(interactive && ring, |row| {
                row.child(focus_ring(&theme, Radius::ROW))
            })
            .when_some(on_click, |row, handler| {
                row.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when_some(self.leading, |row, (art, round)| {
                row.child(artwork(art, Size::ROW_ARTWORK, round, &theme))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        text(TextRole::Body, &theme)
                            .when(self.selected, |title| {
                                title.font_weight(FontWeight::SEMIBOLD)
                            })
                            .truncate()
                            .child(self.title),
                    )
                    .when_some(self.subtitle, |column, subtitle| {
                        column.child(text(TextRole::Secondary, &theme).truncate().child(subtitle))
                    }),
            )
            .when_some(self.trailing, |row, trailing| {
                row.child(text(TextRole::Secondary, &theme).child(trailing))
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

    #[test]
    fn the_ring_is_stronger_under_increased_contrast() {
        let mut theme = Theme::new(true);
        let normal = ring_color(&theme).a;
        theme.increase_contrast = true;
        assert!(ring_color(&theme).a > normal);
        assert!((ring_color(&theme).a - 1.).abs() < f32::EPSILON);
    }
}

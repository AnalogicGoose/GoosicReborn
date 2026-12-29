//! The single-selection category control: search filters such as Songs, Videos, Albums.

use std::rc::Rc;

use gpui::{div, prelude::*, App, ElementId, Role, SharedString, Toggled, Window};

use crate::components::{focus_ring, focus_state};
use crate::glass::glass_surface;
use crate::motion::{blend, follow, hover_fill, Marker, MarkerStyle};
use crate::tokens::{Glass, Motion, Radius, Size, Space, TextRole, Theme};

/// The index a Left or Right key moves to, or `None` at an end (the selection does not wrap).
pub fn step_selection(selected: usize, count: usize, key: &str) -> Option<usize> {
    match key {
        "left" if selected > 0 => Some(selected - 1),
        "right" if selected + 1 < count => Some(selected + 1),
        _ => None,
    }
}

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    label: SharedString,
    items: Vec<SharedString>,
    selected: usize,
    on_select: Option<Rc<dyn Fn(usize, &mut Window, &mut App)>>,
}

impl Segmented {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        items: Vec<SharedString>,
        selected: usize,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items,
            selected,
            on_select: None,
        }
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let count = self.items.len();
        let selected = self.selected;
        let id = self.id.clone();
        let on_select = self.on_select;
        let (focus, ring) = focus_state(&self.id, window, cx);
        // The Mac's picker lifts the chosen segment; it does not fill it with a colour. The lift
        // slides from the last segment chosen to the next.
        let marker = Marker::default();
        let lifted = if theme.dark {
            MarkerStyle {
                color: gpui::white().opacity(0.22),
                radius: Size::CONTROL_HEIGHT / 2.,
                shadow: Vec::new(),
            }
        } else {
            MarkerStyle {
                color: gpui::white(),
                radius: Size::CONTROL_HEIGHT / 2.,
                shadow: vec![gpui::BoxShadow {
                    color: gpui::black().opacity(0.14),
                    offset: gpui::point(gpui::px(0.), gpui::px(1.)),
                    blur_radius: gpui::px(4.),
                    spread_radius: gpui::px(0.),
                    inset: false,
                }],
            }
        };

        let mut capsule = div()
            .id(self.id)
            .role(Role::RadioGroup)
            .aria_label(self.label)
            .track_focus(&focus)
            .relative()
            .flex()
            .items_center()
            .gap(Space::XS)
            .p(Space::XS)
            .rounded_full()
            .child(glass_surface(Glass::Segmented, &theme))
            .child(marker.slide((id.clone(), "marker"), lifted))
            .when(ring, |capsule| {
                capsule.child(focus_ring(&theme, Radius::PLAYER))
            });

        for (i, item) in self.items.into_iter().enumerate() {
            let is_selected = i == selected;
            let style = theme.text(TextRole::Control);
            let segment_id = ElementId::NamedInteger(format!("{id}").into(), i as u64);
            // The words brighten as the lift reaches them, not the moment they are pressed.
            let lit = follow(
                (segment_id.clone(), "lit"),
                if is_selected { 1. } else { 0. },
                Motion::Segment,
                window,
                cx,
            );
            let mut segment = div()
                .id(segment_id.clone())
                .relative()
                .role(Role::RadioButton)
                .aria_label(item.clone())
                .aria_selected(is_selected)
                // A radio button is checked, not only selected; UI Automation and AT-SPI read
                // the two separately.
                .aria_toggled(if is_selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .flex()
                .items_center()
                .justify_center()
                .h(Size::CONTROL_HEIGHT)
                .px(Space::M)
                .rounded_full()
                .cursor_pointer()
                .text_size(style.size)
                .line_height(style.line_height)
                .font_weight(style.weight)
                .text_color(blend(
                    theme.colors.text_secondary,
                    theme.colors.text_primary,
                    lit,
                ));
            segment = if is_selected {
                segment.child(marker.here())
            } else {
                segment.child(hover_fill(
                    &segment_id,
                    Size::CONTROL_HEIGHT / 2.,
                    theme.colors.fill_hover,
                ))
            };
            if let Some(handler) = on_select.clone() {
                segment = segment.on_click(move |_, window, cx| handler(i, window, cx));
            }
            capsule = capsule.child(segment.child(item));
        }

        capsule.when_some(on_select, move |capsule, handler| {
            capsule.on_key_down(move |event, window, cx| {
                if let Some(next) = step_selection(selected, count, event.keystroke.key.as_str()) {
                    handler(next, window, cx);
                    cx.stop_propagation();
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_step_and_stop_at_the_ends() {
        assert_eq!(step_selection(1, 5, "right"), Some(2));
        assert_eq!(step_selection(1, 5, "left"), Some(0));
        assert_eq!(step_selection(0, 5, "left"), None);
        assert_eq!(step_selection(4, 5, "right"), None);
        assert_eq!(step_selection(2, 5, "up"), None);
    }
}

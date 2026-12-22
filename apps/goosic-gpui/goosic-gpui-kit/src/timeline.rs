//! Dragging along a track, and the player's timeline.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, prelude::*, px, relative, AccessibleAction, App, Bounds, ElementId, Entity,
    HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Role,
    SharedString, TouchDragEvent, TouchPhase, Window,
};

use crate::components::{focus_ring, focus_state};
use crate::motion::follow;
use crate::tokens::{Motion, TextRole, Theme};
use crate::OnChange;

/// How far one press of an arrow key moves the song, in seconds.
const STEP: f64 = 10.;

/// How far along the track `x` is, whatever is to either side of it.
fn fraction(bounds: Bounds<Pixels>, x: Pixels) -> f32 {
    (f32::from(x - bounds.origin.x) / f32::from(bounds.size.width).max(1.)).clamp(0., 1.)
}

/// Follows a drag along a track. Lay [`Drag::area`] over the track, and give the control
/// [`Drag::press`]. A drag goes on wherever the pointer is until its button is let go.
#[derive(Clone)]
pub(crate) struct Drag {
    /// Where the pointer has it now, while it is held.
    pub held: Entity<Option<f32>>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    moved: OnChange<f32>,
    released: OnChange<f32>,
}

impl Drag {
    pub fn new(
        id: &ElementId,
        moved: OnChange<f32>,
        released: OnChange<f32>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self {
            held: window.use_keyed_state((id.clone(), "drag"), cx, |_, _| None),
            bounds: Rc::default(),
            moved,
            released,
        }
    }

    fn hold(&self, at: Option<f32>, cx: &mut App) {
        self.held.update(cx, |held, cx| {
            *held = at;
            cx.notify();
        });
    }

    pub fn press(&self) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let drag = self.clone();
        move |event, window, cx| {
            if let Some(bounds) = drag.bounds.get() {
                let at = fraction(bounds, event.position.x);
                drag.hold(Some(at), cx);
                (drag.moved)(at, window, cx);
            }
        }
    }

    pub fn area(&self) -> impl IntoElement {
        let (measured, drag) = (self.bounds.clone(), self.clone());
        canvas(
            move |bounds, window, _| {
                measured.set(Some(bounds));
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |bounds, hitbox, window, _| {
                let touched = drag.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let at = fraction(bounds, event.position.x);
                    let held = touched.held.read(cx).is_some();
                    match event.phase {
                        // Taken from the first contact, or it would become a tap or a scroll.
                        TouchPhase::Started if phase.bubble() && hitbox.is_hovered(window) => {
                            window.prevent_default();
                            cx.stop_propagation();
                            touched.hold(Some(at), cx);
                            (touched.moved)(at, window, cx);
                        }
                        TouchPhase::Moved if phase.capture() && held => {
                            touched.hold(Some(at), cx);
                            (touched.moved)(at, window, cx);
                        }
                        TouchPhase::Ended if phase.capture() && held => {
                            // A quick finger is lifted somewhere it was never reported moving to.
                            (touched.moved)(at, window, cx);
                            touched.hold(None, cx);
                            (touched.released)(at, window, cx);
                        }
                        TouchPhase::Cancelled if phase.capture() && held => {
                            touched.hold(None, cx);
                        }
                        _ => {}
                    }
                });
                // Heard whether or not it is held yet: a trackpad's tap is let go before the press
                // has been drawn.
                let moving = drag.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase.capture() && moving.held.read(cx).is_some() {
                        let at = fraction(bounds, event.position.x);
                        moving.hold(Some(at), cx);
                        (moving.moved)(at, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase.capture()
                        && event.button == MouseButton::Left
                        && drag.held.read(cx).is_some()
                    {
                        drag.hold(None, cx);
                        (drag.released)(fraction(bounds, event.position.x), window, cx);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// The song's position: a hairline that thickens under the pointer and shows the times at either
/// end. They sit on the line's own row, so only the line shortens and nothing else moves.
///
/// Dragging moves the line, and the song once, on release, so the player is not asked for every
/// point on the way. Left and Right move it ten seconds.
#[derive(IntoElement)]
pub struct Timeline {
    id: ElementId,
    position: f64,
    duration: f64,
    format: fn(f64) -> String,
    large: bool,
    on_seek: Option<OnChange<f64>>,
}

impl Timeline {
    /// `format` turns seconds into the text shown and announced, such as "1:29".
    pub fn new(
        id: impl Into<ElementId>,
        position: f64,
        duration: f64,
        format: fn(f64) -> String,
    ) -> Self {
        Self {
            id: id.into(),
            position,
            duration: duration.max(0.),
            format,
            large: false,
            on_seek: None,
        }
    }

    /// The full and the mini player's: thicker, with the times always under it.
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }

    /// Without this the line is still drawn, fainter, and cannot be moved: during an
    /// advertisement, or with nothing playing.
    pub fn on_seek(mut self, handler: impl Fn(f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_seek = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Timeline {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let duration = self.duration;
        let seekable = self.on_seek.clone().filter(|_| duration > 0.);
        let hovered = window.use_keyed_state((self.id.clone(), "hover"), cx, |_, _| false);
        let (focus, ring) = focus_state(&self.id, window, cx);
        let released: OnChange<f32> = match seekable.clone() {
            Some(seek) => Rc::new(move |at, window, cx| seek(at as f64 * duration, window, cx)),
            None => Rc::new(|_, _, _| {}),
        };
        let drag = Drag::new(&self.id, Rc::new(|_, _, _| {}), released, window, cx);
        let held = *drag.held.read(cx);
        let position = held
            .map_or(self.position, |at| at as f64 * duration)
            .clamp(0., duration);
        let part = if duration > 0. {
            (position / duration) as f32
        } else {
            0.
        };
        let near = duration > 0. && (*hovered.read(cx) || held.is_some());
        let shows_times = near && !self.large;
        let thick = follow(
            (self.id.clone(), "thick"),
            if near { 1. } else { 0. },
            Motion::Toggle,
            window,
            cx,
        );
        let thickness = if self.large {
            px(5. + 3. * thick)
        } else {
            px(3. + thick)
        };
        let format = self.format;
        let time = theme.text(TextRole::Time);
        let times = if self.large { 1. } else { thick.clamp(0., 1.) };
        let label = |text: String| {
            div()
                .flex_none()
                .opacity(times)
                .text_size(time.size)
                .line_height(px(10.))
                .text_color(time.color)
                .child(SharedString::from(text))
        };

        let mut line = div()
            .id(self.id)
            .role(if seekable.is_some() {
                Role::Slider
            } else {
                Role::ProgressIndicator
            })
            .aria_label("Playback position")
            .aria_value(format!("{} of {}", format(position), format(duration)))
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(10.))
            .when(seekable.is_none(), |line| line.opacity(0.45))
            .on_hover(move |over, _, cx| {
                let over = *over;
                hovered.update(cx, |hovered, cx| {
                    *hovered = over;
                    cx.notify();
                });
            })
            .when(shows_times, |row| row.child(label(format(position))))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .h(thickness)
                            .rounded_full()
                            .bg(theme.colors.text_primary.opacity(0.15))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(part))
                                    .rounded_full()
                                    .bg(theme.colors.text_primary.opacity(0.6 + 0.25 * thick)),
                            ),
                    )
                    .child(drag.area()),
            )
            .when(shows_times, |row| {
                row.child(label(format!("−{}", format(duration - position))))
            })
            .when(ring, |line| line.child(focus_ring(&theme, px(5.))));
        if let Some(seek) = seekable {
            let by = move |seconds: f64, window: &mut Window, cx: &mut App| {
                seek((position + seconds).clamp(0., duration), window, cx)
            };
            let (keys, forward, back) = (by.clone(), by.clone(), by);
            line = line
                .cursor_pointer()
                .track_focus(&focus)
                .on_mouse_down(MouseButton::Left, drag.press())
                .on_key_down(move |event, window, cx| {
                    let step = match event.keystroke.key.as_str() {
                        "right" => STEP,
                        "left" => -STEP,
                        _ => return,
                    };
                    keys(step, window, cx);
                    cx.stop_propagation();
                })
                .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                    forward(STEP, window, cx)
                })
                .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                    back(-STEP, window, cx)
                });
        }
        if !self.large {
            return line.into_any_element();
        }
        let unknown = || "--:--".to_owned();
        let (passed, left) = if duration > 0. {
            (
                format(position),
                format!("−{}", format(duration - position)),
            )
        } else {
            (unknown(), unknown())
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(line)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(label(passed))
                    .child(label(left)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn a_drag_past_either_end_stays_on_the_track() {
        let bounds = Bounds::new(point(px(100.), px(0.)), size(px(200.), px(4.)));
        assert_eq!(fraction(bounds, px(150.)), 0.25);
        assert_eq!(fraction(bounds, px(20.)), 0.);
        assert_eq!(fraction(bounds, px(900.)), 1.);
    }
}

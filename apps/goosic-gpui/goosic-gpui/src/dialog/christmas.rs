//! Goosic's Christmas greeting: the whole window, for as long as the listener likes. It is a
//! dialog like the others, so it keeps the keyboard to itself, and Escape, Return or its button
//! ends it. The music goes on.

use goosic_gpui_kit::motion::{appear, arrive, follow};
use goosic_gpui_kit::themed;
use gpui::{div, prelude::*, px, FontWeight, Role};

use super::{Button, ButtonStyle, Dialog};
use super::{Context, Space, Theme, Window};
use crate::christmas::{Layout, Scene};
use crate::frame;
use goosic_gpui_kit::Motion;

const TITLE: &str = "Merry Christmas";
const WISH: &str = "Wherever you’re listening, we hope your day is warm, bright and full of music.";

/// The greeting while it is open.
#[derive(Default)]
pub(super) struct Greeting {
    scene: Scene,
    /// It was answered, and is on its way out.
    leaving: bool,
    left: bool,
    /// Nothing of the window shows through it.
    covers: bool,
}

impl Greeting {
    pub(super) fn leave(&mut self) {
        self.leaving = true;
    }

    pub(super) fn rest(&mut self, window: &mut Window, cx: &mut gpui::App) {
        self.scene.rest(window, cx);
    }
}

/// White on the night, whatever the window's own appearance.
fn at_night(of_window: &Theme) -> Theme {
    let mut theme = of_window.with_appearance(true);
    theme.colors.text_secondary = if of_window.increase_contrast {
        theme.colors.text_primary
    } else {
        gpui::white().opacity(0.84)
    };
    theme
}

impl Dialog {
    /// Whether this fills the window, so that nothing beneath it has to be drawn.
    pub fn covers(&self) -> bool {
        self.greeting.as_ref().is_some_and(|held| held.covers)
    }

    pub(super) fn render_christmas(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = at_night(theme);
        let layout = Layout::fit(window.viewport_size());
        let came = appear("christmas-comes", Motion::Backdrop, window, cx);
        let greeting = self.greeting.get_or_insert_default();
        let stays = if greeting.leaving { 0. } else { 1. };
        let stays = follow("christmas-stays", stays, Motion::PanelSwap, window, cx);
        let shown = came * stays;

        greeting.scene.prepare(
            layout,
            |dialog: &mut Dialog| dialog.greeting.as_mut().map(|held| &mut held.scene),
            window,
            cx,
        );
        // The bough comes down once it is there to be seen.
        let hangs = if greeting.scene.arrived() { 1. } else { 0. };
        let lowered = follow("christmas-hangs", hangs, Motion::Backdrop, window, cx);
        let scene = greeting.scene.draw(layout, lowered, &theme, window);

        let covers = shown >= 1.;
        if std::mem::replace(&mut greeting.covers, covers) != covers {
            // The window decides what lies beneath before this is drawn, so it has to look again.
            let dialog = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = dialog.update(cx, |_, cx| cx.notify());
            });
        }
        if greeting.leaving && stays <= 0. && !std::mem::replace(&mut greeting.left, true) {
            self.greeted(window, cx);
        }

        let (title, wish) = if layout.compact {
            (38., 14.)
        } else {
            (60., 17.)
        };
        let words = div()
            .absolute()
            .left_0()
            .right_0()
            .top(layout.bough.bottom())
            .bottom_0()
            .px(Space::XL)
            .pb(Space::L)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_center()
            .child(arrive(
                "christmas-title",
                px(22.),
                div()
                    .id("christmas-title")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(TITLE)
                    .text_size(px(title))
                    .line_height(px(title * 1.12))
                    .font_weight(FontWeight::BOLD)
                    .child(TITLE),
            ))
            .child(
                arrive(
                    "christmas-wish",
                    px(22.),
                    div()
                        .max_w(px(wish * 24.))
                        .pt(Space::S)
                        .text_size(px(wish))
                        .line_height(px(wish * 1.45))
                        .text_color(theme.colors.text_secondary)
                        .child(gpui::text!(id = "christmas-wish", WISH)),
                )
                .nth(2),
            )
            .child(
                arrive(
                    "christmas-done",
                    px(22.),
                    div().pt(px(20.)).child(
                        Button::new("christmas-done", "Back to the Music")
                            .capsule(px(168.))
                            .style(ButtonStyle::Primary)
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.accept(window, cx)),
                            ),
                    ),
                )
                .nth(4),
            );

        themed(
            theme.clone(),
            div()
                .id("dialog")
                .role(Role::Dialog)
                .aria_label(TITLE)
                .aria_description(WISH)
                .track_focus(&self.focus)
                .relative()
                .size_full()
                .overflow_hidden()
                .opacity(shown)
                .text_color(theme.colors.text_primary)
                .child(scene)
                // The window is moved from where it always is.
                .child(frame::drag_band("christmas-band", window, cx))
                .child(words)
                // The window's own buttons lie beneath this, where nothing could press them.
                .children(frame::caption(window, &theme)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_palette_preserves_the_windows_glass_tint() {
        for dark in [false, true] {
            for tint in [0.0, 0.25, 1.0] {
                let window = Theme::new(dark).with_glass_tint(tint);
                let local = at_night(&window);
                assert!(local.dark);
                assert_eq!(local.glass_tint, tint);
            }
        }
    }
}

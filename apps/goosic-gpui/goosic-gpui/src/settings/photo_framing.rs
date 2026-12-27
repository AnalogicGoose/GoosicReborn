//! One display preference for both local photo types, wherever they are previewed.
use crate::backgrounds::PhotoFraming;
use crate::preferences::Preferences;
use goosic_gpui_kit::{Segmented, Theme};
use gpui::{div, prelude::*, AnyElement, App};

pub(super) fn row(theme: &Theme, cx: &App) -> AnyElement {
    let current = Preferences::get(cx).photo_framing;
    let picker = Segmented::new(
        "photo-framing",
        "Photo framing",
        vec!["Fill".into(), "Fit".into()],
        usize::from(current == PhotoFraming::Fit),
    )
    .on_select(|index, _, cx| {
        let next = match index {
            0 => PhotoFraming::Fill,
            1 => PhotoFraming::Fit,
            _ => return,
        };
        if Preferences::get(cx).photo_framing != next {
            Preferences::change(cx, |kept| kept.photo_framing = next);
            cx.refresh_windows();
        }
    });
    super::row(
        "Photo framing",
        Some("Fill crops to the window. Fit shows your whole photo. Applies to all personal backgrounds on this device."),
        div().debug_selector(|| "photo-framing-picker".into()).child(picker),
        theme,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, Context, Modifiers, Render, TestAppContext, Window};

    /// Interact with the production Settings row, not with a mocked callback.
    #[gpui::test]
    fn photo_framing_picker_switches_both_ways(cx: &mut TestAppContext) {
        struct SettingsRow;
        impl Render for SettingsRow {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                row(cx.global::<Theme>(), cx)
            }
        }
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            Preferences::hold(cx);
            let mut theme = Theme::new(false);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let (_, cx) = cx.add_window_view(|_, _| SettingsRow);
        for (fraction, wanted) in [(0.75, PhotoFraming::Fit), (0.25, PhotoFraming::Fill)] {
            cx.run_until_parked();
            let picker = cx.debug_bounds("photo-framing-picker").unwrap();
            cx.simulate_click(
                point(
                    picker.origin.x + picker.size.width * fraction,
                    picker.center().y,
                ),
                Modifiers::none(),
            );
            cx.run_until_parked();
            cx.update(|_, cx| assert_eq!(Preferences::get(cx).photo_framing, wanted));
        }
    }
}

//! The card for one announcement: its title, its words and at most one link to Goosic's pages.

use goosic_gpui_kit::{glass_surface, Button, ButtonStyle, Glass, Radius, Space, TextRole, Theme};
use goosic_shell_support::announcements::Announcement;
use gpui::{div, prelude::*, px, Context};

use super::Dialog;

impl Dialog {
    pub(super) fn render_announcement(
        &self,
        news: Announcement,
        shown: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let large = theme.text(TextRole::ShelfTitle);
        let body = theme.text(TextRole::Body);
        div()
            .id("dialog")
            .role(gpui::Role::Dialog)
            .aria_label(news.title.clone())
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(px(440.))
            .max_w_full()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(Space::M)
            .rounded(Radius::POPOVER)
            .text_color(theme.colors.text_primary)
            .child(glass_surface(Glass::Card, theme))
            .child(
                div()
                    .relative()
                    .text_size(large.size)
                    .line_height(large.line_height)
                    .font_weight(large.weight)
                    .child(news.title),
            )
            .child(
                div()
                    .id("announcement-words")
                    .relative()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(body.size)
                    .line_height(px(18.))
                    .text_color(theme.colors.text_secondary)
                    .children(
                        news.message
                            .split('\n')
                            .map(|paragraph| div().child(paragraph.to_owned())),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .justify_end()
                    .gap(Space::S)
                    .children(news.link.map(|link| {
                        Button::new("announcement-link", link.label)
                            .on_click(move |_, _, cx| cx.open_url(&link.url))
                    }))
                    .child(
                        Button::new("announcement-done", "Done")
                            .style(ButtonStyle::Primary)
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.close(window, cx)),
                            ),
                    ),
            )
    }
}

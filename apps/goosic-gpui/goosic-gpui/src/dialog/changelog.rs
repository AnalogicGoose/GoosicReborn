//! A release archive, not a wall of every document. A final release gets its own edition;
//! an experimental build always stays a straightforward, complete text reader.

use goosic_gpui_kit::keys::{FocusNext, FocusPrevious};
use gpui::{img, point, FontWeight, ObjectFit, Pixels, Role, Toggled};

use super::{
    archive, channel_badge, default_channel, note_block, release_motion, release_sections,
};
use super::{glass_surface, releases_page, Button, ButtonStyle, ChangelogFilter, Dialog, Glass};
use super::{Context, Radius, ReleaseNotes, Space, TextRole, Theme, Window};
use crate::whats_new::showcase::{self, Showcase, ShowcaseImage};
use gpui::{div, prelude::*, px, SharedString};

#[derive(Clone, Copy)]
struct Sheet {
    width: Pixels,
    height: Pixels,
    rail: Pixels,
    inset: Pixels,
    compact: bool,
}

impl Sheet {
    fn fit(view: gpui::Size<Pixels>) -> Self {
        let width = (view.width
            - if view.width < px(760.) {
                px(24.)
            } else {
                px(72.)
            })
        .clamp(px(1.), px(1008.));
        let height = (view.height
            - if view.height < px(660.) {
                px(24.)
            } else {
                px(72.)
            })
        .clamp(px(1.), px(800.));
        let compact = width < px(700.);
        Self {
            width,
            height,
            compact,
            rail: if compact { px(0.) } else { px(172.) },
            inset: if compact { Space::L } else { px(32.) },
        }
    }

    fn picture_height(self) -> Pixels {
        let content = self.width - self.rail - self.inset * 2.;
        (content * 0.46).clamp(px(70.), px(286.))
    }
}

fn supporting(theme: &Theme) -> gpui::Hsla {
    if theme.increase_contrast {
        theme.colors.text_primary
    } else {
        theme.colors.text_secondary
    }
}

fn small_line(theme: &Theme) -> gpui::Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(supporting(theme))
}

fn small(text: impl Into<SharedString>, theme: &Theme) -> gpui::Div {
    small_line(theme).child(text.into())
}

fn paragraph(index: usize, text: &str, theme: &Theme) -> gpui::Div {
    div()
        .text_size(px(14.))
        .line_height(px(22.))
        .text_color(supporting(theme))
        .child(gpui::text!(
            id = ("changelog-intro", index),
            text.to_owned()
        ))
}

fn title(id: &'static str, content: &str, size: Pixels, level: usize) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .role(Role::Heading)
        .aria_level(level)
        .aria_label(content.to_owned())
        .text_size(size)
        .line_height(size * 1.14)
        .font_weight(FontWeight::BOLD)
        .child(content.to_owned())
}

/// A release's own short first sentence makes a stronger cover than repeating its version.
/// Never elevate installer instructions, guesses, a list item or a long first paragraph.
fn cover_copy<'a>(notes: &'a ReleaseNotes, editorial: Option<&'a str>) -> (&'a str, &'a [String]) {
    if let Some(title) = editorial {
        (title, &notes.intro)
    } else if let Some((lead, rest)) = notes
        .intro
        .split_first()
        .filter(|(s, _)| !s.starts_with('•') && s.chars().count() <= 135)
    {
        (lead, rest)
    } else {
        (&notes.headline, &notes.intro)
    }
}

fn metadata(notes: &ReleaseNotes, title_as_cover: bool, theme: &Theme) -> gpui::Div {
    // The archived headline can include a platform. Don't lose that qualification when a
    // tagline leads the page, or repeat the exact same headline twice when no tagline exists.
    let version = if title_as_cover {
        format!("Version {}", notes.version)
    } else {
        notes.headline.clone()
    };
    let installed = option_env!("GOOSIC_VERSION") == Some(notes.version.as_str());
    let spoken = if installed {
        format!("{}. {}. Installed.", version, notes.channel.label())
    } else {
        format!("{}. {}.", version, notes.channel.label())
    };
    div()
        .id("changelog-edition-metadata")
        .role(Role::Group)
        .aria_label(spoken)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(Space::S)
        .child(channel_badge(notes.channel, theme))
        .child(small(version, theme).font_weight(FontWeight::SEMIBOLD))
        .when(installed, |row| row.child(small("Installed", theme)))
}

fn media(
    image: ShowcaseImage,
    sheet: Sheet,
    reveal: &release_motion::Reveal,
    theme: &Theme,
) -> gpui::Div {
    // Only the inner picture moves. A caption, the reader's scroll position and the size of
    // the frame stay fixed even while the native image cache decodes the bundled bytes.
    let art = img(image.source()).object_fit(ObjectFit::Contain);
    let picture = release_motion::hero(reveal, art.size_full(), theme);
    let caption =
        small_line(theme).child(gpui::text!(id = "changelog-figure-caption", image.caption));
    if image.is_icon {
        return div()
            .flex()
            .items_center()
            .gap(Space::L)
            .child(
                div()
                    .size(px(92.))
                    .flex_none()
                    .overflow_hidden()
                    .child(picture),
            )
            .child(caption.flex_1().min_w_0());
    }
    let border = if theme.increase_contrast {
        theme.colors.text_primary
    } else {
        theme.colors.hairline
    };
    div()
        .flex()
        .flex_col()
        .gap(Space::S)
        .child(
            div()
                .w_full()
                .h(sheet.picture_height())
                .flex_none()
                .overflow_hidden()
                .rounded(Radius::COVER)
                .border_1()
                .border_color(border)
                .bg(theme.colors.background)
                .child(picture),
        )
        .child(caption)
}

fn edition(
    notes: &ReleaseNotes,
    showcase: Showcase,
    sheet: Sheet,
    reveal: &release_motion::Reveal,
    theme: &Theme,
) -> gpui::Div {
    let (lead, intro) = cover_copy(notes, showcase.title);
    let heading_size = if sheet.compact { px(28.) } else { px(36.) };
    let cover = div()
        .flex()
        .flex_col()
        .gap(Space::M)
        .child(metadata(notes, lead == notes.headline, theme))
        .child(title("changelog-cover", lead, heading_size, 2))
        .when_some(showcase.image, |cover, image| {
            cover.child(media(image, sheet, reveal, theme).mt(Space::S))
        });

    // Small readable chapters, not an accordion: every part of the authored document remains
    // visible to searching eyes and to assistive technology, including limitations and caveats.
    let chapters = notes.sections.iter().enumerate().map(|(index, section)| {
        // The decorative rule arrives with the first chapter. Words are never hidden by motion.
        let line_width = if index == 0 {
            24. * reveal.chapter_width
        } else {
            24.
        };
        let accent = div().w(px(line_width)).h(px(2.)).bg(supporting(theme));
        let rule = div()
            .w_full()
            .h(px(2.))
            .overflow_hidden()
            .child(accent.relative().when(index == 0, |accent| {
                accent
                    .top(px(reveal.chapter_rise_px))
                    .opacity(reveal.chapter_opacity)
            }));
        div()
            .id(("release-section", index))
            .flex()
            .flex_col()
            .gap(Space::S)
            .child(rule)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(Space::M)
                    .child(
                        small(format!("{:02}", index + 1), theme)
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        div()
                            .id(("changelog-chapter", index))
                            .role(Role::Heading)
                            .aria_level(3)
                            .aria_label(section.title.clone())
                            .min_w_0()
                            .text_size(px(19.))
                            .line_height(px(25.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(section.title.clone()),
                    ),
            )
            .children(
                section
                    .blocks
                    .iter()
                    .enumerate()
                    .map(|(i, block)| note_block(i, block, theme)),
            )
    });

    div()
        .flex_none()
        .min_w_0()
        .w_full()
        .flex()
        .flex_col()
        .gap(Space::XL)
        .child(cover)
        .when(!intro.is_empty(), |page| {
            page.child(
                div().flex().flex_col().gap(Space::M).children(
                    intro
                        .iter()
                        .enumerate()
                        .map(|(i, p)| paragraph(i, p, theme)),
                ),
            )
        })
        .when(!notes.sections.is_empty(), |page| {
            page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(Space::XL)
                    .child(small("IN THIS RELEASE", theme).font_weight(FontWeight::BOLD))
                    .children(chapters),
            )
        })
}

/// Experimental builds never enter the presentation path, decode a showcase image, or animate.
fn plain(notes: &ReleaseNotes, theme: &Theme) -> gpui::Div {
    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(Space::L)
        .child(metadata(notes, true, theme))
        .child(title(
            "changelog-document-title",
            &notes.headline,
            px(22.),
            2,
        ))
        .children(
            notes
                .intro
                .iter()
                .enumerate()
                .map(|(i, p)| paragraph(i, p, theme)),
        )
        .children(release_sections(notes, theme))
}

impl Dialog {
    pub(super) fn reset_archive_scroll(&self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.nav_scroll.set_offset(point(px(0.), px(0.)));
        if let Some(archive) = &self.archive {
            self.nav_scroll.scroll_to_item(archive.selected);
        }
    }

    fn select_release(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.archive.as_mut().is_some_and(|a| a.choose(index)) {
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.nav_scroll.scroll_to_item(index);
            cx.notify();
        }
    }

    fn filter_releases(&mut self, filter: ChangelogFilter, cx: &mut Context<Self>) {
        if self
            .archive
            .as_mut()
            .is_some_and(|a| a.choose_filter(filter))
        {
            self.reset_archive_scroll();
            cx.notify();
        }
    }

    fn release_filters(
        &self,
        active: ChangelogFilter,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let dialog = cx.entity().downgrade();
        let focused = self.archive_filter_focus.is_focused(window);
        div()
            .id("changelog-filter")
            .role(Role::RadioGroup)
            .aria_label("Release type")
            .track_focus(&self.archive_filter_focus)
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(Radius::CONTROL)
            .bg(theme.colors.fill)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(theme.colors.text_primary))
            .on_key_down(cx.listener(|dialog, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let Some(archive) = &dialog.archive else {
                    return;
                };
                let i = ChangelogFilter::ALL
                    .iter()
                    .position(|item| *item == archive.filter)
                    .unwrap_or(0);
                let next = match event.keystroke.key.as_str() {
                    "left" => i.saturating_sub(1),
                    "right" => (i + 1).min(ChangelogFilter::ALL.len() - 1),
                    _ => return,
                };
                dialog.filter_releases(ChangelogFilter::ALL[next], cx);
                cx.stop_propagation();
            }))
            .children(
                ChangelogFilter::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(i, filter)| {
                        let active = active == filter;
                        let dialog = dialog.clone();
                        div()
                            .id(("changelog-filter", i))
                            .debug_selector(|| format!("changelog-filter-{i}"))
                            .role(Role::RadioButton)
                            .aria_label(filter.label())
                            .aria_selected(active)
                            .aria_toggled(if active {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                            .aria_position_in_set(i + 1)
                            .aria_size_of_set(ChangelogFilter::ALL.len())
                            .when(active && focused, |r| r.aria_active_descendant())
                            .h(px(28.))
                            .px(Space::S)
                            .rounded(Radius::SIDEBAR_ROW)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .when(active, |r| {
                                r.bg(theme.colors.selection)
                                    .text_color(theme.colors.text_primary)
                            })
                            .when(!active, |r| {
                                r.text_color(supporting(theme))
                                    .hover(|style| style.bg(theme.colors.fill_hover))
                            })
                            .on_click(move |_, window, cx| {
                                let _ = dialog.update(cx, |dialog, cx| {
                                    window.focus(&dialog.archive_filter_focus, cx);
                                    dialog.filter_releases(filter, cx);
                                });
                            })
                            .child(filter.label())
                    }),
            )
    }

    fn release_index(
        &self,
        a: &archive::Archive,
        sheet: Sheet,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.archive_nav_focus.is_focused(window);
        let dialog = cx.entity().downgrade();
        let index = div()
            .id("changelog-nav")
            .role(Role::RadioGroup)
            .aria_label("Release versions")
            .aria_description("Use the arrow keys to read another version.")
            .track_focus(&self.archive_nav_focus)
            .track_scroll(&self.nav_scroll)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .gap(px(3.))
            .p(Space::XS)
            .rounded(Radius::CONTROL)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(theme.colors.text_primary))
            .when(sheet.compact, |nav| nav.flex_row().overflow_x_scroll())
            .when(!sheet.compact, |nav| nav.flex_col().overflow_y_scroll())
            .on_key_down(cx.listener(|dialog, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let Some(a) = &dialog.archive else {
                    return;
                };
                if let Some(next) =
                    archive::key_target(a.selected, a.visible.len(), event.keystroke.key.as_str())
                {
                    dialog.select_release(next, cx);
                    cx.stop_propagation();
                }
            }))
            .children(a.visible.iter().enumerate().map(|(i, release)| {
                let active = i == a.selected;
                let dialog = dialog.clone();
                let name = format!("{} · {}", release.headline, release.channel.label());
                div()
                    .id(("changelog-version", i))
                    .role(Role::RadioButton)
                    .aria_label(name)
                    .aria_selected(active)
                    .aria_toggled(if active {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .aria_position_in_set(i + 1)
                    .aria_size_of_set(a.visible.len())
                    .when(active && focused, |r| r.aria_active_descendant())
                    .flex_none()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .min_h(px(34.))
                    .px(Space::M)
                    .py(Space::XS)
                    .rounded(Radius::SIDEBAR_ROW)
                    .cursor_pointer()
                    .when(active, |r| {
                        r.bg(theme.colors.selection)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |r| r.hover(|s| s.bg(theme.colors.fill_hover)))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .child(release.version.clone()),
                    )
                    .when(a.filter == ChangelogFilter::All && !sheet.compact, |r| {
                        r.child(small(release.channel.label(), theme))
                    })
                    .on_click(move |_, window, cx| {
                        let _ = dialog.update(cx, |dialog, cx| {
                            window.focus(&dialog.archive_nav_focus, cx);
                            dialog.select_release(i, cx);
                        });
                    })
            }));
        div()
            .flex_none()
            .flex()
            .gap(Space::XS)
            .bg(theme.colors.fill)
            .when(sheet.compact, |r| {
                r.w_full()
                    .h(px(52.))
                    .flex_row()
                    .items_center()
                    .px(Space::S)
                    .border_b_1()
                    .border_color(theme.colors.hairline)
            })
            .when(!sheet.compact, |r| {
                r.w(sheet.rail)
                    .min_h_0()
                    .flex_col()
                    .p(Space::S)
                    .border_r_1()
                    .border_color(theme.colors.hairline)
                    .rounded_bl(Radius::POPOVER)
                    .child(
                        small("Versions", theme)
                            .font_weight(FontWeight::SEMIBOLD)
                            .pl(Space::M)
                            .pt(Space::S),
                    )
            })
            .child(index)
    }

    fn page_notes(&self, key: &str) -> bool {
        let max = self.scroll.max_offset().y;
        let current = self.scroll.offset().y;
        let page = (self.scroll.bounds().size.height - px(32.)).max(px(24.));
        let y = match key {
            "down" => current - px(32.),
            "up" => current + px(32.),
            "pagedown" => current - page,
            "pageup" => current + page,
            "home" => px(0.),
            "end" => -max,
            _ => return false,
        };
        self.scroll.set_offset(point(px(0.), y.clamp(-max, px(0.))));
        true
    }

    pub(super) fn render_changelog(
        &self,
        shown: f32,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let archive = self
            .archive
            .as_ref()
            .expect("history is created before opening the archive");
        let notes = archive.current();
        let showcase = notes.and_then(showcase::for_release);
        let stable = notes
            .zip(showcase.as_ref())
            .filter(|(n, s)| s.image.is_some() || !n.sections.is_empty())
            .map(|(n, _)| n.version.as_str());
        let reveal = release_motion::reveal(
            stable,
            showcase.as_ref().is_some_and(|s| s.image.is_some()),
            theme,
            window,
            cx,
        );
        let sheet = Sheet::fit(window.viewport_size());
        let content = match (notes, showcase) {
            (Some(notes), Some(showcase)) => edition(notes, showcase, sheet, &reveal, theme),
            (Some(notes), None) => plain(notes, theme),
            (None, _) => paragraph(0, "No releases in this channel.", theme),
        };
        let url = releases_page(default_channel(self.state.read(cx)));
        let n = archive.visible.len();
        let label = if n == 1 {
            "1 release".to_owned()
        } else {
            format!("{n} releases")
        };
        let group_title = div()
            .min_w_0()
            .flex()
            .items_baseline()
            .gap(Space::S)
            .child(title("changelog-title", "Changelog", px(19.), 1))
            .child(small(label, theme));
        let filters = self
            .release_filters(archive.filter, theme, window, cx)
            .into_any_element();
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(Space::S)
            .child(
                Button::new("changelog-github", "GitHub")
                    .on_click(move |_, _, cx| cx.open_url(url)),
            )
            .child(
                Button::new("changelog-done", "Done")
                    .style(ButtonStyle::Primary)
                    .on_click(cx.listener(|dialog, _, window, cx| dialog.close(window, cx))),
            );
        let toolbar = div()
            .flex()
            .items_center()
            .gap(Space::S)
            .when(sheet.compact, |bar| bar.w_full().justify_between())
            .when(sheet.width < px(388.), |bar| bar.flex_col().items_start())
            .child(filters)
            .child(actions);
        let header = div()
            .relative()
            .flex_none()
            .flex()
            .gap(Space::S)
            .px(Space::L)
            .py(Space::M)
            .border_b_1()
            .border_color(theme.colors.hairline)
            .when(sheet.compact, |h| h.flex_col())
            .when(!sheet.compact, |h| h.items_center().justify_between())
            .child(group_title)
            .child(toolbar);

        div()
            .id("dialog")
            .debug_selector(|| "changelog-sheet".to_owned())
            .role(Role::Dialog)
            .aria_label("Changelog")
            .track_focus(&self.focus)
            .relative()
            .top(px(14.) * (1. - shown))
            .occlude()
            .w(sheet.width)
            .h(sheet.height)
            .rounded(Radius::POPOVER)
            .flex()
            .flex_col()
            .text_color(theme.colors.text_primary)
            // The filter is the first tab stop and the reader is the last in both layouts.
            // Keep Tab in this actual modal, rather than moving into the player beneath it.
            .on_action(cx.listener(|dialog, _: &FocusNext, window, cx| {
                if dialog.archive_reader_focus.is_focused(window) || dialog.focus.is_focused(window)
                {
                    window.focus(&dialog.archive_filter_focus, cx);
                } else {
                    window.focus_next(cx);
                }
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|dialog, _: &FocusPrevious, window, cx| {
                if dialog.archive_filter_focus.is_focused(window) || dialog.focus.is_focused(window)
                {
                    window.focus(&dialog.archive_reader_focus, cx);
                } else {
                    window.focus_prev(cx);
                }
                cx.stop_propagation();
            }))
            .child(glass_surface(Glass::Card, theme))
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(sheet.compact, |r| r.flex_col())
                    .when(!sheet.compact, |r| r.flex_row())
                    .child(self.release_index(archive, sheet, theme, window, cx))
                    .child(
                        div()
                            .id("changelog-list")
                            .role(Role::Group)
                            .aria_label(notes.map_or_else(
                                || "Release notes".into(),
                                |r| format!("Release notes for {}", r.version),
                            ))
                            .aria_description(
                                "Use the arrow or Page Up and Page Down keys to scroll.",
                            )
                            .track_focus(&self.archive_reader_focus)
                            .track_scroll(&self.scroll)
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_y_scroll()
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .focus_visible(|s| s.border_color(theme.colors.text_primary))
                            .px(sheet.inset)
                            .pt(if sheet.compact { Space::L } else { Space::XL })
                            .pb(px(40.))
                            .on_key_down(cx.listener(
                                |dialog, event: &gpui::KeyDownEvent, _, cx| {
                                    if !event.keystroke.modifiers.modified()
                                        && dialog.page_notes(&event.keystroke.key)
                                    {
                                        cx.notify();
                                        cx.stop_propagation();
                                    }
                                },
                            ))
                            .child(content),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialog::Ask;
    use goosic_gpui::state::ShellState;
    use gpui::{size, Modifiers, TestAppContext};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn the_sheet_and_its_picture_fit_a_narrow_or_short_window() {
        for (width, height) in [(320., 400.), (552., 560.), (1280., 820.)] {
            let s = Sheet::fit(size(px(width), px(height)));
            assert!(s.width < px(width) && s.height < px(height));
            assert_eq!(s.compact, width < 700.);
            assert!(s.picture_height() > px(0.) && s.picture_height() <= px(286.));
        }
    }

    #[test]
    fn cover_uses_a_short_lead_once_and_never_drops_an_archival_intro() {
        let mut notes = crate::whats_new::parse(
            "1.2.3",
            crate::whats_new::ReleaseChannel::Stable,
            "# Goosic 1.2.3\n\nThe little window.\n\nIt stays beside your work.",
        );
        assert_eq!(
            cover_copy(&notes, None),
            ("The little window.", &notes.intro[1..])
        );
        assert_eq!(
            cover_copy(&notes, Some("The archive")),
            ("The archive", &notes.intro[..])
        );
        notes.intro[0] = "long installation instructions ".repeat(12);
        assert_eq!(cover_copy(&notes, None), ("Goosic 1.2.3", &notes.intro[..]));
    }

    #[gpui::test]
    fn settings_changelog_selection_reader_and_keyboard_work_without_a_service(
        cx: &mut TestAppContext,
    ) {
        let closed = Rc::new(Cell::new(false));
        cx.update(|cx| {
            goosic_gpui_kit::init(cx);
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
        });
        let (dialog, cx) = cx.add_window_view({
            let closed = closed.clone();
            move |window, cx| {
                let state = cx.new(|_| ShellState::default());
                Dialog::new(
                    Ask::Changelog,
                    state,
                    Rc::new(move |_, _| closed.set(true)),
                    window,
                    cx,
                )
            }
        });
        cx.simulate_resize(size(px(552.), px(560.)));
        cx.run_until_parked();
        let bounds = cx.debug_bounds("changelog-sheet").unwrap();
        assert!(bounds.size.width < px(552.) && bounds.size.height < px(560.));
        assert!(cx.debug_bounds("changelog-cover").is_some());

        // The release list is one stop. Tab moves into the notes and then wraps to the filter.
        cx.simulate_keystrokes("tab");
        assert!(cx.update(|window, cx| dialog.read(cx).archive_reader_focus.is_focused(window)));
        cx.simulate_keystrokes("end");
        cx.run_until_parked();
        assert!(dialog.read_with(cx, |d, _| d.scroll.offset().y < px(0.)));
        cx.simulate_keystrokes("tab");
        assert!(cx.update(|window, cx| dialog.read(cx).archive_filter_focus.is_focused(window)));
        cx.simulate_keystrokes("shift-tab");
        assert!(cx.update(|window, cx| dialog.read(cx).archive_reader_focus.is_focused(window)));

        // A click on Experimental is the same route used by the real sheet in Settings.
        let at = cx.debug_bounds("changelog-filter-2").unwrap().center();
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("changelog-document-title").is_some());
        assert!(cx.debug_bounds("changelog-cover").is_none());
        assert_eq!(dialog.read_with(cx, |d, _| d.scroll.offset().y), px(0.));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(closed.get());
    }
}

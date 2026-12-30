//! A release archive. Each release is one page over its own colours, with a wide picture that runs
//! into it, as an artist's does. An experimental build is a plain, complete text reader.

use goosic_gpui_kit::keys::{FocusNext, FocusPrevious};
use goosic_gpui_kit::motion::{hover_fill, Marker, MarkerStyle};
use goosic_gpui_kit::{themed, Opening};
use gpui::{point, size, FontWeight, Pixels, Role, Toggled};

use super::stage::{self, Place};
use super::{archive, channel_badge, default_channel, Offer};
use super::{releases_page, Button, ButtonStyle, ChangelogFilter, Dialog};
use super::{Block, Context, Radius, ReleaseNotes, Space, Theme, Window};
use crate::whats_new::showcase::{self, Showcase, ShowcaseImage, ICON};
use crate::whats_new::{ReleaseChannel, Section};
use gpui::{div, prelude::*, px};

/// The bar over the page, which the picture's head fades out under.
const BAR: Pixels = px(56.);
/// The longest line of notes that is comfortable to read.
const COLUMN: Pixels = px(600.);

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
        let margin = |narrow| if narrow { px(24.) } else { px(72.) };
        let width = (view.width - margin(view.width < px(760.))).clamp(px(1.), px(1080.));
        let height = (view.height - margin(view.height < px(660.))).clamp(px(1.), px(820.));
        let compact = width < px(700.);
        Self {
            width,
            height,
            compact,
            rail: if compact { px(0.) } else { px(184.) },
            inset: if compact { Space::L } else { px(40.) },
        }
    }

    /// Across the whole reader, so only its head and foot have to run into the page.
    fn picture(self, image: ShowcaseImage) -> gpui::Size<Pixels> {
        let width = self.width - self.rail;
        let (wide, tall) = image.size;
        size(width, width * (tall as f32 / wide as f32))
    }

    /// Above the page's first line, for the picture's head to fade out in. Beside the rail that is
    /// under the bar.
    fn head(self) -> Pixels {
        if self.compact {
            px(32.)
        } else {
            BAR
        }
    }
}

/// White words over a release's colours, whatever the window's own appearance.
fn over_colours(of_window: &Theme) -> Theme {
    let mut theme = of_window.with_appearance(true);
    theme.colors.text_secondary = if of_window.increase_contrast {
        theme.colors.text_primary
    } else {
        gpui::white().opacity(0.82)
    };
    theme
}

fn small(text: impl IntoElement, theme: &Theme) -> gpui::Div {
    div()
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(theme.colors.text_secondary)
        .child(text)
}

fn title(id: &'static str, content: &str, size: Pixels, level: usize) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(|| id.to_owned())
        .role(Role::Heading)
        .aria_level(level)
        .aria_label(content.to_owned())
        .text_size(size)
        .line_height(size * 1.12)
        .font_weight(FontWeight::BOLD)
        .child(content.to_owned())
}

/// The version as people read it: "0.5.0 beta 2".
fn spoken(version: &str) -> String {
    version.replace("-beta.", " beta ")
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

fn metadata(
    notes: &ReleaseNotes,
    title_as_cover: bool,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    // The archived headline can include a platform. Don't lose that qualification when a
    // tagline leads the page, or repeat the exact same headline twice when no tagline exists.
    let version = if title_as_cover {
        format!("Version {}", spoken(&notes.version))
    } else {
        notes.headline.clone()
    };
    let installed = option_env!("GOOSIC_VERSION") == Some(notes.version.as_str());
    let mut said = format!("{version}. {}.", notes.channel.label());
    if installed {
        said.push_str(" Installed.");
    }
    div()
        .id("changelog-edition-metadata")
        .role(Role::Group)
        .aria_label(said)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(Space::S)
        .child(small(version, theme).font_weight(FontWeight::SEMIBOLD))
        .child(channel_badge(notes.channel, theme))
        .when(installed, |row| row.child(small("Installed", theme)))
}

/// Notes at one size, with a hanging bullet so that a wrapped line lines up with the words above.
///
/// Each part is a text of its own to a screen reader, `index` within its chapter.
fn block(index: usize, block: &Block, text: Pixels, theme: &Theme) -> gpui::Div {
    let words = |words: &str| gpui::text!(id = ("release-body", index), words.to_owned());
    let line = || {
        div()
            .text_size(text)
            .line_height(text * 1.54)
            .text_color(theme.colors.text_secondary)
    };
    match block {
        Block::Paragraph(part) => line().child(words(part)),
        Block::Bullet(part) => div()
            .flex()
            .gap(Space::S)
            .child(line().flex_none().w(px(10.)).child("•"))
            .child(line().flex_1().min_w_0().child(words(part))),
    }
}

/// The line under a chapter's title that says what it means for the listener. Release notes give
/// one to every change, and none to a remark such as what is still unchecked.
fn tagline(section: &Section) -> Option<(&str, &[Block])> {
    match section.blocks.split_first()? {
        (Block::Paragraph(line), rest) if !rest.is_empty() && line.chars().count() <= 90 => {
            Some((line, rest))
        }
        _ => None,
    }
}

fn chapter(
    index: usize,
    section: &Section,
    offer: Offer,
    sheet: Sheet,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let heading = |size: Pixels| {
        div()
            .id(("changelog-chapter", index))
            .role(Role::Heading)
            .aria_level(3)
            .aria_label(section.title.clone())
            .text_size(size)
            .line_height(size * 1.2)
            .font_weight(FontWeight::BOLD)
            .child(section.title.clone())
    };
    let chapter = div().id(("release-section", index)).flex().flex_col();
    let chapter = match tagline(section) {
        Some((line, rest)) => chapter
            .gap(Space::S)
            .child(heading(if sheet.compact { px(21.) } else { px(26.) }))
            .child(
                div()
                    .text_size(px(17.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(gpui::text!(id = "release-tagline", line.to_owned())),
            )
            .children(
                rest.iter()
                    .enumerate()
                    .map(|(i, part)| block(i, part, px(15.), theme)),
            ),
        None => chapter.gap(Space::XS).child(heading(px(15.))).children(
            section
                .blocks
                .iter()
                .enumerate()
                .map(|(i, part)| block(i, part, px(13.), theme)),
        ),
    };
    chapter.children(offer(section))
}

/// A stable release: its picture, what it is about in a few large words, and its changes.
fn edition(
    notes: &ReleaseNotes,
    showcase: Showcase,
    picture: Option<gpui::AnyElement>,
    offer: Offer,
    sheet: Sheet,
    theme: &Theme,
) -> gpui::Div {
    let (lead, intro) = cover_copy(notes, showcase.title);
    let centred = || {
        div()
            .w_full()
            .px(sheet.inset)
            .flex()
            .flex_col()
            .items_center()
            .text_center()
    };
    // A long introduction is instructions, which are read from the left.
    let brief = intro.iter().map(|p| p.chars().count()).sum::<usize>() <= 320;
    let introduction = div()
        .w_full()
        .max_w(COLUMN)
        .flex()
        .flex_col()
        .gap(Space::M)
        .when(!brief, |words| words.text_left())
        .children(intro.iter().enumerate().map(|(i, words)| {
            let size = if brief { px(17.) } else { px(15.) };
            block(i, &Block::Paragraph(words.clone()), size, theme)
        }));
    div()
        .flex_none()
        .min_w_0()
        .w_full()
        .flex()
        .flex_col()
        .children(picture)
        .child(
            centred()
                .relative()
                .pt(Space::XL)
                .gap(Space::M)
                .child(metadata(notes, lead == notes.headline, theme).justify_center())
                .child(
                    title(
                        "changelog-cover",
                        lead,
                        if sheet.compact { px(28.) } else { px(40.) },
                        2,
                    )
                    .max_w(px(680.)),
                )
                .when(!intro.is_empty(), |cover| cover.child(introduction)),
        )
        .child(
            div()
                .w_full()
                .px(sheet.inset)
                .flex()
                .justify_center()
                .child(
                    div()
                        .w_full()
                        .max_w(COLUMN)
                        .pt(px(52.))
                        .flex()
                        .flex_col()
                        .gap(px(40.))
                        .children(
                            notes.sections.iter().enumerate().map(|(index, section)| {
                                chapter(index, section, offer, sheet, theme)
                            }),
                        )
                        .children(showcase.image.map(|image| {
                            let words = format!("Pictured: {}", image.caption);
                            small(gpui::text!(id = "changelog-figure-caption", words), theme)
                        })),
                ),
        )
}

/// An experimental build: every note, at one size, with nothing staged around it.
fn plain(notes: &ReleaseNotes, offer: Offer, sheet: Sheet, theme: &Theme) -> gpui::Div {
    div()
        .w_full()
        .flex_none()
        .px(sheet.inset)
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(COLUMN)
                .pt(Space::XL)
                .flex()
                .flex_col()
                .gap(Space::XL)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(Space::M)
                        .child(metadata(notes, true, theme))
                        .child(title(
                            "changelog-document-title",
                            &notes.headline,
                            px(28.),
                            2,
                        ))
                        .children(notes.intro.iter().enumerate().map(|(i, words)| {
                            block(i, &Block::Paragraph(words.clone()), px(15.), theme)
                        })),
                )
                .children(notes.sections.iter().enumerate().map(|(index, section)| {
                    div()
                        .id(("release-section", index))
                        .flex()
                        .flex_col()
                        .gap(Space::XS)
                        .child(
                            div()
                                .id(("changelog-chapter", index))
                                .role(Role::Heading)
                                .aria_level(3)
                                .aria_label(section.title.clone())
                                .text_size(px(15.))
                                .line_height(px(21.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(section.title.clone()),
                        )
                        .children(
                            section
                                .blocks
                                .iter()
                                .enumerate()
                                .map(|(i, part)| block(i, part, px(13.), theme)),
                        )
                        .children(offer(section))
                })),
        )
}

/// Which child of the list a release is: the marker is laid in it before them.
pub(super) fn row_of(index: usize) -> usize {
    index + 1
}

/// The fill behind the chosen release or filter, which slides from one to the next.
fn fill(theme: &Theme, radius: Pixels) -> MarkerStyle {
    MarkerStyle {
        color: theme.colors.selection,
        radius,
        shadow: Vec::new(),
    }
}

impl Dialog {
    pub(super) fn reset_archive_scroll(&self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.nav_scroll.set_offset(point(px(0.), px(0.)));
        if let Some(archive) = &self.archive {
            self.nav_scroll.scroll_to_item(row_of(archive.selected));
        }
    }

    fn select_release(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.archive.as_mut().is_some_and(|a| a.choose(index)) {
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.nav_scroll.scroll_to_item(row_of(index));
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
        let mark = Marker::default();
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
            .rounded_full()
            .bg(theme.colors.fill_strong)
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
            .relative()
            .child(mark.track("changelog-filter-marker", fill(theme, px(14.))))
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
                            .px(Space::M)
                            .rounded_full()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .relative()
                            .when(active, |r| {
                                r.child(mark.here()).text_color(theme.colors.text_primary)
                            })
                            .when(!active, |r| {
                                let id = ("changelog-filter-fill", i).into();
                                r.text_color(theme.colors.text_secondary).child(hover_fill(
                                    &id,
                                    px(14.),
                                    theme.colors.fill_hover,
                                ))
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
        let mark = Marker::default();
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
            .relative()
            .child(mark.track("changelog-marker", fill(theme, Radius::SIDEBAR_ROW)))
            .children(a.visible.iter().enumerate().map(|(i, release)| {
                let active = i == a.selected;
                let dialog = dialog.clone();
                let name = format!("{} · {}", release.headline, release.channel.label());
                // The archive borrows the immutable bundled notes. A release keeps
                // this ID even when a filter moves it to another row.
                let release: &'static _ = *release;
                let version = release.version.as_str();
                div()
                    .id(version)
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
                    .h(px(32.))
                    .px(Space::M)
                    .rounded(Radius::SIDEBAR_ROW)
                    .cursor_pointer()
                    .when(active, |r| {
                        r.child(mark.here()).font_weight(FontWeight::SEMIBOLD)
                    })
                    // Stable releases are the ones to find; the builds between them step back.
                    .when(
                        !active && release.channel == ReleaseChannel::Experimental,
                        |r| r.text_color(theme.colors.text_secondary),
                    )
                    .relative()
                    .when(!active, |r| {
                        let fill = theme.colors.fill_hover;
                        r.child(hover_fill(&version.into(), Radius::SIDEBAR_ROW, fill))
                    })
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .child(spoken(&release.version)),
                    )
                    .on_click(move |_, window, cx| {
                        let _ = dialog.update(cx, |dialog, cx| {
                            let Some(at) = dialog.archive.as_ref().and_then(|archive| {
                                archive
                                    .visible
                                    .iter()
                                    .position(|edition| edition.version == version)
                            }) else {
                                return;
                            };
                            window.focus(&dialog.archive_nav_focus, cx);
                            dialog.select_release(at, cx);
                        });
                    })
            }));
        div()
            .relative()
            .flex_none()
            .flex()
            .when(sheet.compact, |r| {
                r.w_full().h(px(48.)).flex_row().items_center().px(Space::S)
            })
            .when(!sheet.compact, |r| {
                r.w(sheet.rail)
                    .min_h_0()
                    .flex_col()
                    .px(Space::S)
                    .pb(Space::S)
                    // One step darker than the page, as the sidebar is.
                    .rounded_l(Radius::POPOVER)
                    .bg(gpui::black().opacity(0.2))
                    .child(
                        div()
                            .flex_none()
                            .h(BAR)
                            .pl(Space::M)
                            .flex()
                            .items_center()
                            .child(title("changelog-title", "Changelog", px(19.), 1)),
                    )
            })
            .child(index)
    }

    /// Moves the keyboard from the notes to the button in them, and brings it into view.
    fn focus_offer(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_next(cx);
        let Some(at) = self.offer.get() else { return };
        let page = self.scroll.bounds();
        if at.top() < page.top() + BAR || at.bottom() > page.bottom() - Space::L {
            let max = self.scroll.max_offset().y;
            let y = self.scroll.offset().y + page.center().y - at.center().y;
            self.scroll.set_offset(point(px(0.), y.clamp(-max, px(0.))));
            cx.notify();
        }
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
        &mut self,
        opens: &Opening,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = over_colours(theme);
        let sheet = Sheet::fit(window.viewport_size());
        let notes = self.archive.as_ref().and_then(|archive| archive.current());
        let showcase = notes.and_then(showcase::for_release);
        let own = showcase.and_then(|showcase| showcase.image);
        let image = own.unwrap_or(ICON);
        self.stage
            .show_bundled((image.name, image.bytes), |d| &mut d.stage, window, cx);
        let place = Place {
            sheet: size(sheet.width, sheet.height),
            left: sheet.rail,
            // Under the title, the controls and the versions when they are above the page.
            top: sheet.head() + if sheet.compact { px(136.) } else { px(0.) },
            size: sheet.picture(image),
        };
        let kept = if own.is_some() {
            stage::kept(-self.scroll.offset().y, place.size.height)
        } else {
            0.
        };
        stage::make(&mut self.stage, place, kept, window, cx);
        let colours = || stage::colours(&self.stage, place.sheet, kept, &theme);
        // It fades as it goes, as an artist's does, and is never drawn as high as the sheet's
        // rounded corners, which would not cut it.
        let above = if sheet.compact {
            -sheet.head()
        } else {
            -self.scroll.offset().y - BAR + Radius::POPOVER
        };
        let picture = own.map(|image| {
            div()
                .id("changelog-picture")
                .debug_selector(|| "changelog-picture".to_owned())
                .role(Role::Image)
                .aria_label(image.caption)
                .flex_none()
                .w(place.size.width)
                .h(place.size.height)
                .relative()
                .opacity(kept)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(above)
                        .w_full()
                        .h((place.size.height * 1.3 - above).max(px(0.)))
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .top(-above)
                                .child(self.stage.picture((place.size.width, place.size.height))),
                        ),
                )
                .into_any_element()
        });

        let archive = self
            .archive
            .as_ref()
            .expect("history is created before opening the archive");
        let offer = self.offer(cx);
        let content = match (notes, showcase) {
            (Some(notes), Some(showcase)) => {
                edition(notes, showcase, picture, &offer, sheet, &theme)
            }
            (Some(notes), None) => plain(notes, &offer, sheet, &theme),
            (None, _) => div()
                .p(sheet.inset)
                .child(small("No releases in this channel.", &theme)),
        };
        let url = releases_page(default_channel(self.state.read(cx)));
        let controls = div()
            .flex()
            .items_center()
            .gap(Space::S)
            .when(sheet.compact, |bar| bar.w_full().justify_between())
            .when(sheet.width < px(388.), |bar| bar.flex_col().items_start())
            .child(self.release_filters(archive.filter, &theme, window, cx))
            .child(
                div()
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
                            .on_click(
                                cx.listener(|dialog, _, window, cx| dialog.close(window, cx)),
                            ),
                    ),
            );
        // Words go under the bar as they scroll. It is the sheet's own colours again, so that
        // nothing marks where it ends, and it lets the picture's head show until then.
        let under = (-self.scroll.offset().y / px(28.)).clamp(0., 1.);
        let bar = div().absolute().top_0().left_0().w_full().h(BAR).child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .opacity(under)
                .child(colours().left(-sheet.rail)),
        );
        let reader = div()
            .id("changelog-list")
            .role(Role::Group)
            .aria_label(notes.map_or_else(
                || "Release notes".into(),
                |r| format!("Release notes for {}", r.version),
            ))
            .aria_description("Use the arrow or Page Up and Page Down keys to scroll.")
            .track_focus(&self.archive_reader_focus)
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .pt(sheet.head())
            .pb(px(56.))
            .on_key_down(cx.listener(|dialog, event: &gpui::KeyDownEvent, _, cx| {
                if !event.keystroke.modifiers.modified() && dialog.page_notes(&event.keystroke.key)
                {
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(content);
        // Drawn over the page rather than around it, so that it takes no room from the picture.
        let ring = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .rounded(Radius::POPOVER)
            .border_2()
            .border_color(theme.colors.text_primary);
        let reading =
            self.archive_reader_focus.is_focused(window) && window.last_input_was_keyboard();
        let reader = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(reader)
            .when(!sheet.compact, |r| r.child(bar))
            .when(reading, |r| r.child(ring));
        let index = self.release_index(archive, sheet, &theme, window, cx);

        let card = div()
            .id("dialog")
            .debug_selector(|| "changelog-sheet".to_owned())
            .role(Role::Dialog)
            .aria_label("Changelog")
            .track_focus(&self.focus)
            .relative()
            .map(|card| opens.held(card))
            .occlude()
            .w(sheet.width)
            .h(sheet.height)
            .rounded(Radius::POPOVER)
            .when(opens.still(), |card| card.shadow_2xl())
            .flex()
            .flex_col()
            .text_color(theme.colors.text_primary)
            // The filter is the first tab stop and the reader, with what its notes offer, is the
            // last in both layouts.
            // Keep Tab in this actual modal, rather than moving into the player beneath it.
            .on_action(cx.listener(|dialog, _: &FocusNext, window, cx| {
                let reader = &dialog.archive_reader_focus;
                if reader.is_focused(window) && dialog.offer.get().is_some() {
                    dialog.focus_offer(window, cx);
                } else if reader.contains_focused(window, cx) || dialog.focus.is_focused(window) {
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
                    if dialog.offer.get().is_some() {
                        dialog.focus_offer(window, cx);
                    }
                } else {
                    window.focus_prev(cx);
                }
                cx.stop_propagation();
            }))
            .child(opens.mark())
            .child(colours());
        let body = div().relative().flex_1().min_h_0().flex();
        let card = if sheet.compact {
            card.child(
                div()
                    .relative()
                    .flex_none()
                    .p(Space::M)
                    .flex()
                    .flex_col()
                    .gap(Space::S)
                    // Clear of the window's own buttons, which are over this corner on a Mac.
                    .child(title("changelog-title", "Changelog", px(19.), 1).text_center())
                    .child(controls),
            )
            .child(body.flex_col().child(index).child(reader))
        } else {
            // Last, to lie over the page, and first in the tab order all the same: the sheet's
            // own actions see to that.
            card.child(body.flex_row().child(index).child(reader))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h(BAR)
                        .px(Space::L)
                        .flex()
                        .items_center()
                        .child(controls),
                )
        };
        themed(theme.clone(), card)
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
    fn local_palette_preserves_the_windows_glass_tint() {
        for dark in [false, true] {
            for tint in [0.0, 0.25, 1.0] {
                let window = Theme::new(dark).with_glass_tint(tint);
                let local = over_colours(&window);
                assert!(local.dark);
                assert_eq!(local.glass_tint, tint);
            }
        }
    }

    #[test]
    fn the_sheet_and_its_picture_fit_a_narrow_or_short_window() {
        for (width, height) in [(320., 400.), (552., 560.), (1280., 820.)] {
            let s = Sheet::fit(size(px(width), px(height)));
            assert!(s.width < px(width) && s.height < px(height));
            assert_eq!(s.compact, width < 700.);
            // The words are seen under it before anything is scrolled.
            for image in [
                ICON,
                showcase_image("0.4.7"),
                showcase_image("0.4.8"),
                showcase_image("0.4.9"),
            ] {
                let tall = s.head() + s.picture(image).height;
                assert!(tall > px(0.) && tall < s.height * 0.75, "{width}x{height}");
            }
        }
    }

    fn showcase_image(version: &str) -> ShowcaseImage {
        let notes = crate::whats_new::all();
        let notes = notes.iter().find(|n| n.version == version).unwrap();
        showcase::for_release(notes).unwrap().image.unwrap()
    }

    #[test]
    fn a_change_has_a_tagline_and_a_remark_does_not() {
        let notes = crate::whats_new::parse(
            "1.2.3",
            crate::whats_new::ReleaseChannel::Stable,
            "# Goosic 1.2.3\n\n## A change\n\nIn a few words.\n\nAnd then in full.\n\n\
             ## Linux\n\nOne paragraph, and nothing after it.",
        );
        assert_eq!(tagline(&notes.sections[0]).unwrap().0, "In a few words.");
        assert!(tagline(&notes.sections[1]).is_none());
        assert_eq!(spoken("0.5.0-beta.2"), "0.5.0 beta 2");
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
        // A release with a picture, whose notes have nothing of their own to press.
        dialog.update(cx, |dialog, cx| dialog.read_release("0.4.8", cx));
        cx.simulate_resize(size(px(552.), px(560.)));
        cx.run_until_parked();
        let bounds = cx.debug_bounds("changelog-sheet").unwrap();
        assert!(bounds.size.width < px(552.) && bounds.size.height < px(560.));
        assert!(cx.debug_bounds("changelog-cover").is_some());
        // The title is under the picture, which runs across the sheet.
        let picture = cx.debug_bounds("changelog-picture").unwrap();
        assert_eq!(picture.size.width, bounds.size.width);
        assert!(cx.debug_bounds("changelog-cover").unwrap().top() >= picture.bottom());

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
        assert!(cx.debug_bounds("changelog-picture").is_none());
        assert_eq!(dialog.read_with(cx, |d, _| d.scroll.offset().y), px(0.));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(closed.get());
    }
}

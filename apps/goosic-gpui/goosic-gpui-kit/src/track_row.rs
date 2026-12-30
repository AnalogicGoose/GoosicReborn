//! A song in a list, as Music draws one: by number on an album, by its cover elsewhere.

use std::rc::Rc;

use gpui::{div, prelude::*, px, App, ClickEvent, ElementId, Pixels, Role, SharedString, Window};

use crate::components::{draw_glyph, focus_ring, focus_state, picture, Artwork, OnClick};
use crate::icons::Icon;
use crate::keys::{is_space, SONG};
use crate::motion::{hover_fill, Pointed};
use crate::origin::Origin;
use crate::tokens::{Radius, Size, Space, TextRole, Theme};

/// What a row leads with.
pub enum Lead {
    Number(usize),
    Cover(Artwork),
}

/// Pressing it once selects it and twice plays it; Return plays it, Space is left to the window,
/// and Up and Down move between rows. The number or cover becomes a Play button under the pointer,
/// and a speaker on the song that is playing.
#[derive(IntoElement)]
pub struct TrackRow {
    id: ElementId,
    title: SharedString,
    lead: Lead,
    detail: SharedString,
    album: Option<SharedString>,
    duration: SharedString,
    explicit: bool,
    unavailable: bool,
    /// The song playing now, and whether it is sounding.
    playing: Option<bool>,
    last: bool,
    position: (usize, usize),
    on_play: OnClick,
    later: Option<(bool, OnClick)>,
    origin: Option<Origin>,
}

/// The mark of an explicit song, in the colour of the text beside it.
pub fn explicit_badge(color: gpui::Hsla, letter: gpui::Hsla) -> gpui::Div {
    div()
        .flex_none()
        .size(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(2.5))
        .bg(color)
        .text_size(px(9.))
        .line_height(px(12.))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(letter)
        .child("E")
}

impl TrackRow {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        lead: Lead,
        on_play: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            lead,
            detail: SharedString::default(),
            album: None,
            duration: SharedString::default(),
            explicit: false,
            unavailable: false,
            playing: None,
            last: false,
            position: (1, 1),
            on_play: Rc::new(on_play),
            later: None,
            origin: None,
        }
    }

    /// The line under the title.
    /// How tall a row is, with the line under it. A long page leaves room for the rows it has not
    /// built.
    pub fn height(numbered: bool, theme: &Theme) -> Pixels {
        let words = theme.text(TextRole::Body).line_height
            + Space::XXS
            + theme.text(TextRole::Secondary).line_height;
        let lead = if numbered {
            NUMBER_HEIGHT
        } else {
            Size::ROW_ARTWORK
        };
        words.max(lead) + padding(numbered) * 2. + LINE
    }

    /// Marks the cover as what the menu it opens comes out of. A number is not a surface: that
    /// row's menu comes out of the pointer.
    pub fn origin(mut self, origin: &Origin) -> Self {
        self.origin = Some(origin.clone());
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = detail.into();
        self
    }

    /// A column of its own for the album, on a playlist.
    pub fn album(mut self, album: impl Into<SharedString>) -> Self {
        self.album = Some(album.into());
        self
    }

    pub fn duration(mut self, duration: impl Into<SharedString>) -> Self {
        self.duration = duration.into();
        self
    }

    pub fn explicit(mut self, explicit: bool) -> Self {
        self.explicit = explicit;
        self
    }

    /// A song that is listed but cannot be played: dimmed, marked and never offering Play. Choosing
    /// it still answers, so that the caller can say why nothing plays.
    pub fn unavailable(mut self, unavailable: bool) -> Self {
        self.unavailable = unavailable;
        self
    }

    pub fn playing(mut self, playing: Option<bool>) -> Self {
        self.playing = playing;
        self
    }

    /// Whether the song is kept in Listen Later, and what a press on its clock does. The clock shows
    /// while the row is pointed at or chosen; the song's menu has the same action.
    pub fn later(
        mut self,
        saved: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.later = Some((saved, Rc::new(on_click)));
        self
    }

    /// Its place, one-based, and how many rows there are. The last has no line under it.
    pub fn position(mut self, index: usize, of: usize) -> Self {
        self.position = (index, of);
        self.last = index == of;
        self
    }
}

const LEAD_NUMBER: Pixels = px(28.);
const NUMBER_HEIGHT: Pixels = px(30.);
const LINE: Pixels = px(1.);

fn padding(numbered: bool) -> Pixels {
    px(if numbered { 10. } else { 6. })
}

const DURATION: Pixels = px(44.);

/// How much is left of a song that cannot be played.
pub const UNAVAILABLE_OPACITY: f32 = 0.45;
/// What such a song says when it is pointed at.
pub const UNAVAILABLE_TIP: &str = "This song isn’t available on YouTube Music";

/// The clock that keeps something in Listen Later, or a check when it is kept already. It is for the
/// pointer: with the keyboard the same action is in the menu, so a list keeps one stop for each row.
pub(crate) fn later_button(
    id: impl Into<ElementId>,
    saved: bool,
    color: gpui::Hsla,
    press: OnClick,
) -> impl IntoElement {
    let (icon, label) = if saved {
        (Icon::Check, "Remove from Listen Later")
    } else {
        (Icon::Clock, "Listen Later")
    };
    row_button(id, icon, label, color, press).debug_selector(|| "listen-later".into())
}

/// A round button on a row, for the pointer alone.
pub(crate) fn row_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    color: gpui::Hsla,
    press: OnClick,
) -> gpui::Stateful<gpui::Div> {
    let (id, label) = (id.into(), label.into());
    let fill = hover_fill(&id, Size::MIN_HIT_TARGET / 2., color.opacity(0.14));
    div()
        .id(id)
        .relative()
        .child(fill)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex_none()
        .size(Size::MIN_HIT_TARGET)
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .tooltip(crate::tooltip(label))
        .child(draw_glyph(icon.into(), px(17.), color))
        .on_click(move |event, window, cx| {
            press(event, window, cx);
            cx.stop_propagation();
        })
}

impl RenderOnce for TrackRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let colors = theme.colors.clone();
        let (focus, ring) = focus_state(&self.id, window, cx);
        let chosen = focus.is_focused(window);
        let hover = colors.fill_hover;
        let pointed = Pointed::default();
        let small = theme.text(TextRole::Secondary);
        let quiet = |text: SharedString| {
            div()
                .text_size(small.size)
                .line_height(small.line_height)
                .text_color(small.color)
                .truncate()
                .child(text)
        };

        let (numbered, width) = match &self.lead {
            Lead::Number(_) => (true, LEAD_NUMBER),
            Lead::Cover(_) => (false, Size::ROW_ARTWORK),
        };
        let mark = if numbered {
            colors.text_primary
        } else {
            gpui::white()
        };
        let speaker = self.playing.map(|sounding| {
            let icon = if sounding {
                Icon::VolumeHigh
            } else {
                Icon::VolumeLow
            };
            draw_glyph(icon.into(), px(15.), mark)
        });
        let playing = self.playing.is_some();
        let unavailable = self.unavailable;
        let over = || {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(Radius::ROW_ARTWORK)
        };
        let play = self.on_play.clone();
        let lead = div()
            .id((self.id.clone(), "play"))
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w(width)
            .h(if numbered { NUMBER_HEIGHT } else { width })
            .child(match self.lead {
                Lead::Number(number) => {
                    let rests = if playing { 0. } else { 1. };
                    let lit = if unavailable { rests } else { 0. };
                    let number = quiet(number.to_string().into());
                    pointed
                        .lights("number", (rests, lit), number)
                        .into_any_element()
                }
                Lead::Cover(art) => picture(art, (width, width), Radius::ROW_ARTWORK, &theme),
            })
            .child(match speaker {
                Some(speaker) => over()
                    .when(!numbered, |shade| shade.bg(gpui::black().opacity(0.35)))
                    .child(speaker)
                    .into_any_element(),
                // An album's number stays; a cover is marked, as YouTube Music marks it.
                None if unavailable => over()
                    .when(!numbered, |shade| {
                        shade
                            .debug_selector(|| "track-unavailable".into())
                            .bg(gpui::black().opacity(0.55))
                            .child(draw_glyph(Icon::Info.into(), px(18.), mark))
                    })
                    .into_any_element(),
                None => {
                    let shade = over()
                        .when(!numbered, |shade| shade.bg(gpui::black().opacity(0.35)))
                        .child(draw_glyph(Icon::Play.into(), px(18.), mark));
                    pointed.lights("shade", (0., 1.), shade).into_any_element()
                }
            })
            .children(
                self.origin
                    .filter(|_| !numbered)
                    .map(|origin| origin.mark(Radius::ROW_ARTWORK)),
            )
            .on_click(move |event, window, cx| {
                // The second press of a double-click has already been answered by the first.
                if event.click_count() == 1 {
                    play(event, window, cx);
                }
                cx.stop_propagation();
            });

        let title = theme.text(TextRole::Body);
        // A song with no line under it keeps the row's height, with its title in the middle.
        let two_lines = title.line_height + Space::XXS + small.line_height;
        let words = div()
            .flex()
            .flex_col()
            .justify_center()
            .flex_1()
            .min_w_0()
            .min_h(two_lines)
            .gap(Space::XXS)
            .child(
                div()
                    .debug_selector(|| "track-title".into())
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(title.size)
                            .line_height(title.line_height)
                            .when(playing, |t| t.font_weight(gpui::FontWeight::SEMIBOLD))
                            .text_color(title.color)
                            .child(self.title.clone()),
                    )
                    .when(self.explicit, |line| {
                        line.child(explicit_badge(colors.text_secondary, colors.background))
                    }),
            )
            .when(!self.detail.is_empty(), |words| {
                words.child(quiet(self.detail.clone()))
            });

        let mut announced = self.detail.to_string();
        for part in [
            unavailable.then(|| "Unavailable".to_owned()),
            self.explicit.then(|| "Explicit".to_owned()),
            self.album.as_ref().map(ToString::to_string),
            Some(self.duration.to_string()),
            self.playing.map(|on| {
                if on {
                    "Playing"
                } else {
                    "Current track, paused"
                }
                .to_owned()
            }),
        ]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        {
            announced.push_str(", ");
            announced.push_str(&part);
        }

        let play = self.on_play;
        let id = self.id.clone();
        let clockless = unavailable && self.later.is_none();
        let later = self.later.map(|(saved, press)| {
            let rests = if chosen { 1. } else { 0. };
            let clock = later_button((id.clone(), "later"), saved, colors.text_primary, press);
            pointed.lights("later", (rests, 1.), clock)
        });
        let row = div()
            .id(self.id)
            .debug_selector(|| "track-row".into())
            .role(Role::ListItem)
            .aria_label(self.title)
            .aria_description(announced)
            .aria_selected(chosen)
            .aria_position_in_set(self.position.0)
            .aria_size_of_set(self.position.1)
            .relative()
            .child(pointed.watch())
            .flex()
            .items_center()
            .gap(Space::M)
            .px(Space::S)
            .py(padding(numbered))
            .rounded(Radius::ROW)
            .when(unavailable, |row| {
                row.opacity(UNAVAILABLE_OPACITY)
                    .tooltip(crate::tooltip(UNAVAILABLE_TIP))
            })
            .track_focus(&focus)
            .key_context(SONG)
            .when(chosen, |row| row.bg(colors.selection))
            .when(!chosen, |row| {
                row.child(hover_fill(&id, Radius::ROW, hover))
            })
            .on_click(move |event, window, cx| {
                if event.is_keyboard() && !is_space(event) || event.click_count() == 2 {
                    play(event, window, cx);
                }
            })
            .on_key_down(|event, window, cx| {
                // With a modifier they are the window's, such as the volume.
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "down" => window.focus_next(cx),
                    "up" => window.focus_prev(cx),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(lead)
            .child(words)
            .when_some(self.album, |row, album| {
                row.child(
                    quiet(album)
                        .debug_selector(|| "track-album".into())
                        .flex_1()
                        .min_w_0(),
                )
            })
            .children(later)
            // A song that cannot be played has no such button, and its album stays in its column.
            .when(clockless, |row| {
                row.child(div().flex_none().w(Size::MIN_HIT_TARGET))
            })
            .child(
                quiet(self.duration)
                    .flex_none()
                    .min_w(DURATION)
                    .text_right(),
            )
            .when(ring, |row| row.child(focus_ring(&theme, Radius::ROW)));
        div().flex().flex_col().child(row).when(!self.last, |list| {
            // The line starts under the title, not under the number or the cover.
            list.child(
                div()
                    .ml(Space::S + width + Space::M)
                    .h(LINE)
                    .bg(colors.hairline.opacity(0.6)),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn the_album_keeps_its_column_in_a_song_that_cannot_be_played(cx: &mut gpui::TestAppContext) {
        struct Song {
            unavailable: bool,
        }

        impl Render for Song {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let row = TrackRow::new("song", "Title", Lead::Number(1), |_, _, _| {})
                    .album("Album")
                    .duration("3:20")
                    .unavailable(self.unavailable);
                div().w(px(700.)).child(if self.unavailable {
                    row
                } else {
                    row.later(false, |_, _, _| {})
                })
            }
        }

        cx.update(|cx| {
            crate::init(cx);
            cx.set_global(Theme::new(false));
        });
        let (song, cx) = cx.add_window_view(|_, _| Song { unavailable: false });
        cx.run_until_parked();
        let column = cx.debug_bounds("track-album").expect("album");
        song.update(cx, |song, cx| {
            song.unavailable = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("track-album"), Some(column));
    }
}

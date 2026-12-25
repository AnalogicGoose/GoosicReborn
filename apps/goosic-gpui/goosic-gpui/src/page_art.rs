//! The still field of a picture's own colours behind an album, a playlist or an artist
//! (UI_DESIGN.md). It is the full player's treatment, drawn when the picture or its place changes
//! and never on a clock.
//!
//! The field fills the window, and shows through the sidebar and the side panel beside the page. At the picture's borders it has the borders' own colours, so the
//! picture runs into it, and it is held to one depth throughout so that white words can be read
//! anywhere on it.

use goosic_gpui_kit::{Size, Space, Theme};
use goosic_shell_support::artwork_field::Scene;
use goosic_shell_support::immersive::Cover;
use gpui::{div, prelude::*, px, rgb, AnyElement, App, Hsla, Pixels, Window};

use crate::bleed::{Bleed, Cut};
use crate::hero::visibility;
use crate::page::Insets;

/// A collection's colour until its cover gives it one. Neutral, since any colour could follow.
const DEFAULT_TINT: u32 = 0x1c1c1e;
/// The cover's side, not counting what carries on past its edges.
const SIDE: Pixels = px(280.);
const STACKED_SIDE: Pixels = px(210.);
/// Between the cover and the words beside it, which clear most of what the cover carries on as.
pub const GAP: Pixels = px(56.);
/// The same before the cover, and between it and what is below.
const LEAD: Pixels = px(18.);
const BELOW: Pixels = px(28.);
/// The least room the words need to stand beside the cover.
const WORDS: Pixels = px(280.);
/// The colours are made again each time the cover has moved this far. They are too soft for a
/// smaller step to be seen.
const STEP: Pixels = px(4.);

/// The page beside a docked sidebar: where it begins in the window, and how wide it is.
#[derive(Clone, Copy)]
pub struct Room {
    pub left: Pixels,
    pub width: Pixels,
}

/// What a picture's place and the page's colours are made with.
pub struct Behind<'a> {
    pub scrolled: Pixels,
    pub tint: Hsla,
    pub theme: &'a Theme,
}

pub fn default_tint() -> Hsla {
    rgb(DEFAULT_TINT).into()
}

/// The cover's side, and whether the words go under it.
pub fn cover_side(insets: Insets, width: Pixels) -> (Pixels, bool) {
    let room = width - insets.left - insets.right - Space::S - Space::XL - LEAD;
    if room < SIDE + GAP + WORDS {
        (STACKED_SIDE, true)
    } else {
        (SIDE, false)
    }
}

/// The cover's place on the page, for the cover itself or nothing while it loads.
pub fn slot(side: Pixels, stacked: bool) -> gpui::Div {
    div()
        .size(side)
        .flex_none()
        .ml(LEAD)
        .when(stacked, |slot| slot.mb(BELOW))
}

/// The space under a header whose cover is beside its words.
pub fn below(stacked: bool) -> Pixels {
    if stacked {
        Space::S
    } else {
        Space::S + BELOW
    }
}

/// How far up the colours follow the cover. Once it has left the page they stay as they are.
fn followed(scrolled: Pixels, foot: Pixels) -> Pixels {
    STEP * (scrolled.clamp(px(0.), foot) / STEP).round()
}

fn units(length: Pixels) -> f64 {
    f32::from(length).into()
}

/// The largest picture of `aspect` inside a square of `side`, which is how it is drawn there.
fn fitted((x, y): (Pixels, Pixels), side: Pixels, aspect: f64) -> Cover {
    let side = units(side);
    let (width, height) = (side * aspect.min(1.), side / aspect.max(1.));
    Cover {
        x: units(x) + (side - width) / 2.,
        y: units(y) + (side - height) / 2.,
        width,
        height,
    }
}

/// A banner over a hero of `width` by `height`: it fills both, from the top, and is never cut at
/// its foot, which is where it carries on into the page.
fn banner(width: Pixels, height: Pixels, aspect: f64) -> Cover {
    let tall = units(height).max(units(width) / aspect);
    let wide = tall * aspect;
    Cover {
        x: (units(width) - wide) / 2.,
        y: 0.,
        width: wide,
        height: tall,
    }
}

fn layer(
    bleed: &mut Bleed,
    cover: Cover,
    (strength, continues): (f64, f64),
    behind: &Behind,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Div {
    let viewport = window.viewport_size();
    let scene = Scene {
        width: units(viewport.width),
        height: units(viewport.height),
        cover,
        continues,
        // Words can be anywhere, so nowhere keeps the picture's full brightness.
        controls_y: f64::MIN,
        strength,
        seconds: 0.,
    };
    let shade = if behind.theme.increase_contrast {
        0.5
    } else {
        0.2
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .children(bleed.field(scene, false, window, cx).map(|field| {
            div().absolute().size_full().child(field).child(
                div()
                    .absolute()
                    .size_full()
                    .bg(gpui::black().opacity(shade)),
            )
        }))
}

/// The same colours over the glass of a column beside the page, `left` in the window. The glass
/// alone keeps little more than how dark they are. What slides beneath it still shows a little,
/// unless the listener asked for solid surfaces, and it stays a step darker than the page.
pub fn over_glass(
    bleed: &Bleed,
    left: Pixels,
    tint: Hsla,
    theme: &Theme,
    window: &Window,
) -> AnyElement {
    let viewport = window.viewport_size();
    let solid = theme.reduce_transparency || theme.performance;
    let shade = if theme.increase_contrast { 0.55 } else { 0.32 };
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .opacity(if solid { 1. } else { 0.75 })
        .bg(tint)
        .child(
            div()
                .absolute()
                .top_0()
                .left(-left)
                .w(viewport.width)
                .h(viewport.height)
                .children(bleed.same_field()),
        )
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::black().opacity(shade)),
        )
        .into_any_element()
}

fn page(tint: Hsla, layer: gpui::Div) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .bg(tint)
        .child(layer)
        .into_any_element()
}

/// Behind an album or a playlist. Its cover is drawn by the page itself, so that it scrolls with
/// the words beside it, and the colours follow it there.
pub fn collection(
    bleed: &mut Bleed,
    insets: Insets,
    page_width: Pixels,
    behind: &Behind,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (side, _) = cover_side(insets, page_width);
    let x = insets.left + Space::S + LEAD;
    let y = Size::TITLE_BAR + Space::XL + Space::S;
    let y = y - followed(behind.scrolled, y + side);
    let cover = fitted((x, y), side, bleed.aspect());
    // Across the whole page, so that no edge of the change can be seen.
    let continues = units(page_width);
    page(
        behind.tint,
        layer(bleed, cover, (1., continues), behind, window, cx),
    )
}

/// Behind an artist: the banner, or the portrait in a circle, over its colours. The picture stays
/// where it is while the page scrolls over it, and dissolves into the colours.
pub fn artist(
    bleed: &mut Bleed,
    room: Room,
    height: Pixels,
    behind: &Behind,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let width = room.width;
    let mut cover = if bleed.cut() == Cut::Circle {
        // Under it is room for the name.
        let side = (height - px(290.)).clamp(px(80.), px(240.));
        fitted(((width - side) / 2., px(52.)), side, bleed.aspect())
    } else {
        banner(width, height, bleed.aspect())
    };
    cover.x += units(room.left);
    let shown = visibility(behind.scrolled, height);
    // The colours let go of the picture as it does, or a blurred copy of it would stay behind.
    // While the artist loads there is still the cover of the album it was opened from. Its colours
    // fade out, but it has no place here itself, sharp or blurred.
    let has_picture = bleed.cut() != Cut::Whole;
    let strength = if has_picture {
        f64::from((shown * 24.).round() / 24.)
    } else {
        0.
    };
    // A banner's foot is as wide as the page, and carried far it would be stripes behind the songs.
    let continues = cover.height * 0.6;
    let place = |length: f64| px(length as f32);
    let picture = (shown > 0. && has_picture).then(|| {
        div()
            .absolute()
            .left(place(cover.x))
            .top(place(cover.y))
            .opacity(shown)
            .child(bleed.picture((place(cover.width), place(cover.height))))
    });
    page(
        behind.tint,
        layer(bleed, cover, (strength, continues), behind, window, cx).children(picture),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_follow_the_cover_until_it_has_gone() {
        assert_eq!(followed(px(0.), px(400.)), px(0.));
        assert_eq!(followed(px(-30.), px(400.)), px(0.));
        assert_eq!(followed(px(101.), px(400.)), px(100.));
        assert_eq!(followed(px(101.5), px(400.)), followed(px(100.5), px(400.)));
        assert_eq!(followed(px(9000.), px(400.)), px(400.));
    }

    #[test]
    fn the_words_go_under_the_cover_when_there_is_no_room_beside_it() {
        let insets = Insets {
            left: px(24.),
            right: px(24.),
        };
        assert_eq!(cover_side(insets, px(1200.)), (SIDE, false));
        assert_eq!(cover_side(insets, px(600.)), (STACKED_SIDE, true));
        // The side panel takes the same room as a narrower window.
        let with_panel = Insets {
            left: px(24.),
            right: px(624.),
        };
        assert_eq!(cover_side(with_panel, px(1200.)), (STACKED_SIDE, true));
    }

    #[test]
    fn a_wide_cover_is_centred_in_its_square() {
        let cover = fitted((px(10.), px(20.)), px(320.), 16. / 9.);
        assert_eq!((cover.x, cover.y), (10., 90.));
        assert_eq!((cover.width, cover.height), (320., 180.));
    }

    #[test]
    fn a_banner_covers_the_hero_and_keeps_its_foot() {
        // Narrow: as tall as the hero, and cut evenly at the sides.
        let narrow = banner(px(600.), px(360.), 2.4);
        assert_eq!((narrow.width, narrow.height), (864., 360.));
        assert_eq!(narrow.x, -132.);
        // Wide: the foot lies under the hero's instead of being cut off by it.
        let wide = banner(px(1920.), px(620.), 2.4);
        assert_eq!((wide.x, wide.width, wide.height), (0., 1920., 800.));
    }
}

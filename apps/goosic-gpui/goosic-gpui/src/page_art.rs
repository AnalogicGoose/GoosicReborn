//! The still field of a picture's own colours behind an album, a playlist or an artist
//! (UI_DESIGN.md). It is the full player's treatment, drawn when the picture or its place changes
//! and never on a clock.
//!
//! The field fills the window, and shows through the sidebar and the side panel beside the page. At the picture's borders it has the borders' own colours, so the
//! picture runs into it, and it is held to one depth throughout so that white words can be read
//! anywhere on it.

use goosic_gpui_kit::decor::HERO_UNDER_NAME;
use goosic_gpui_kit::{Size, Space, Theme};
use goosic_shell_support::artwork_field::{Reads, Scene};
use goosic_shell_support::immersive::Cover;
use gpui::{div, prelude::*, px, rgb, AnyElement, App, Hsla, Pixels, Window};

use crate::bleed::{Bleed, Cut};
use crate::hero::visibility;
use crate::page::Insets;
use crate::veil::{veil, Sheet};

/// A collection's colour until its cover gives it one. Neutral, since any colour could follow.
const DEFAULT_TINT: u32 = 0x1c1c1e;
/// The cover's side, not counting what carries on past its edges.
const SIDE: Pixels = px(280.);
const STACKED_SIDE: Pixels = px(210.);
/// Between the cover and the words beside it, which clear what the cover carries on as.
pub const GAP: Pixels = px(56.);
const BELOW: Pixels = px(28.);
/// The least room the words need to stand beside the cover.
const WORDS: Pixels = px(280.);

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

/// Where a page's colours stand. They are made once, and then only moved or faded while the page
/// scrolls: making them for each step of a scroll cost the window its frame rate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    /// How far up they have gone with the page: below nothing while it is pulled past its top.
    up: Pixels,
    /// How far above the window they begin, for that.
    head: Pixels,
    /// Their height, with what comes into the window as they do.
    height: Pixels,
    /// Where they begin in the window, and how wide they are.
    left: Pixels,
    width: Pixels,
    /// How much of the picture's place in them still shows.
    kept: f32,
}

/// What is behind a page, and the same again over what has scrolled under the title bar.
pub struct Backing {
    pub layer: AnyElement,
    pub veil: Option<AnyElement>,
}

/// The colours with the picture's place in them, and without.
const WITH: usize = 0;
const WITHOUT: usize = 1;
/// The colours under a cover with no edge. What makes them dark enough lies over the cover too, so
/// they are not yet.
const UNDER: usize = 1;

/// Further than a page can be pulled or thrown past its top.
const HEAD: Pixels = px(72.);

impl Stand {
    /// Those that go with a cover until its `foot` has left the window, and then stay.
    fn scrolled(
        scrolled: Pixels,
        foot: Pixels,
        window: Pixels,
        (left, width): (Pixels, Pixels),
    ) -> Self {
        Self {
            up: scrolled.clamp(-HEAD, foot),
            head: HEAD,
            height: HEAD + window + foot,
            left,
            width,
            kept: 1.,
        }
    }

    fn make(
        self,
        bleed: &mut Bleed,
        cover: Cover,
        continues: f64,
        window: &mut Window,
        cx: &mut App,
    ) {
        let scene = |strength| Scene {
            width: units(window.viewport_size().width),
            height: units(self.height),
            cover,
            continues,
            // Words can be anywhere, so nowhere keeps the picture's full brightness.
            words_x: None,
            controls_y: f64::MIN,
            plain: false,
            strength,
            seconds: 0.,
        };
        let (with, without) = (scene(1.), scene(0.));
        if self.kept > 0. {
            bleed.make(WITH, with, false, window, cx);
        }
        if self.kept < 1. {
            bleed.make(WITHOUT, without, false, window, cx);
        }
    }

    /// The colours in a parent that begins `left` in the window.
    fn colours(self, bleed: &Bleed, left: Pixels) -> gpui::Div {
        let without = (self.kept < 1.).then(|| bleed.made(WITHOUT)).flatten();
        let with = (self.kept > 0.).then(|| bleed.made(WITH)).flatten();
        div()
            .absolute()
            .top(-self.up - self.head)
            .left(self.left - left)
            .w(self.width)
            .h(self.height)
            .children(without)
            .children(with.map(|with| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .opacity(self.kept)
                    .child(with)
            }))
    }
}

pub fn default_tint() -> Hsla {
    rgb(DEFAULT_TINT).into()
}

/// The cover's side, and whether the words go under it.
pub fn cover_side(insets: Insets, width: Pixels) -> (Pixels, bool) {
    let room = width - insets.left - insets.right - Space::XL;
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

fn page(
    bleed: &Bleed,
    stand: Stand,
    behind: &Behind,
    // What stands on the colours, and how strongly.
    picture: Option<(f32, &dyn Fn() -> gpui::Div)>,
    window: &Window,
) -> Backing {
    let shade = if behind.theme.increase_contrast {
        0.5
    } else {
        0.2
    };
    let tint = || div().size_full().bg(behind.tint).into_any_element();
    let colours = || stand.colours(bleed, px(0.)).into_any_element();
    let dark = || div().size_full().bg(gpui::black()).into_any_element();
    let standing = || {
        div()
            .size_full()
            .children(picture.map(|(_, picture)| picture()))
            .into_any_element()
    };
    let mut sheets: Vec<Sheet> = vec![(1., &tint)];
    if bleed.has_colours() {
        sheets.extend([(1., &colours as _), (shade, &dark as _)]);
    }
    if let Some((shown, _)) = picture {
        sheets.push((shown, &standing));
    }
    let veil = veil(behind.scrolled, window.viewport_size(), &sheets);
    let layer = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .bg(behind.tint)
        .when(bleed.has_colours(), |page| {
            page.child(stand.colours(bleed, px(0.))).child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(gpui::black().opacity(shade)),
            )
        })
        .children(picture.map(|(shown, picture)| picture().opacity(shown)))
        .into_any_element();
    Backing { layer, veil }
}

/// The same colours over the glass of a column beside the page, `left` in the window. The glass
/// alone keeps little more than how dark they are. What slides beneath it still shows a little,
/// unless the listener asked for solid surfaces, and it stays a step darker than the page.
pub fn over_glass(
    bleed: &Bleed,
    stand: Stand,
    left: Pixels,
    tint: Hsla,
    theme: &Theme,
) -> AnyElement {
    let solid = theme.reduce_transparency || theme.performance;
    // Under dark words the colour is to stay as light as it is on the page, but for a hint of an edge.
    let (shade, strength) = match (theme.dark, theme.increase_contrast) {
        (false, _) => (0.05, 0.92),
        (true, true) => (0.55, 0.75),
        (true, false) => (0.32, 0.75),
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .opacity(if solid { 1. } else { strength })
        .bg(tint)
        .child(stand.colours(bleed, left))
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

/// Behind an album or a playlist: its cover, which has no edge here either, and its colours all over
/// the window, under one shade for the words. All three go up together as the page scrolls. The page
/// keeps the cover's place ([`slot`]) and draws nothing there.
pub fn collection(
    bleed: &mut Bleed,
    insets: Insets,
    page_width: Pixels,
    behind: &Behind,
    window: &mut Window,
    cx: &mut App,
) -> (Backing, Stand) {
    let (side, stacked) = cover_side(insets, page_width);
    let x = insets.left;
    let y = Size::TITLE_BAR + Space::XL + Space::S;
    // The page moves aside as the sidebar opens, and its colours go with the cover as they are. They
    // reach far enough either way for that, or they would be made again for every step of it.
    let (nearest, furthest) = (
        Size::SIDEBAR_INSET + Size::SIDEBAR_RAIL + Space::GUTTER,
        Size::SIDEBAR_WIDTH + Space::GUTTER,
    );
    let room = window.viewport_size();
    let stand = Stand::scrolled(
        behind.scrolled,
        y + side,
        room.height,
        (x - furthest, room.width + furthest - nearest),
    );
    let across = units(stand.width);
    let at = furthest;
    let scene = Scene {
        width: across,
        height: units(stand.height),
        // The room for it: a video's picture lies in the middle of that.
        cover: fitted((at, y + stand.head), side, 1.),
        continues: units(side),
        words_x: Some(if stacked {
            2. * across
        } else {
            units(at + side + GAP)
        }),
        controls_y: units(stand.head + y + side + BELOW),
        plain: true,
        strength: 1.,
        seconds: 0.,
    };
    let least = if behind.theme.increase_contrast {
        0.4
    } else {
        0.
    };
    let reads = Reads::page(units(side), least);
    bleed.make(UNDER, scene, false, window, cx);
    bleed.make_shaded(WITH, scene, reads, window, cx);
    let shade = bleed.shade(scene, reads, window, cx);
    let over = |child| {
        div()
            .absolute()
            .top(-stand.up - stand.head)
            .left(stand.left)
            .w(stand.width)
            .h(stand.height)
            .children(child)
    };
    let tint = || div().size_full().bg(behind.tint).into_any_element();
    // What scrolls under the title bar goes into the colours, and the cover with it.
    let colours = || stand.colours(bleed, px(0.)).into_any_element();
    let mut sheets: Vec<Sheet> = vec![(1., &tint)];
    if bleed.has_colours() {
        sheets.push((1., &colours));
    }
    let veil = veil(behind.scrolled, window.viewport_size(), &sheets);
    let cover = div()
        .debug_selector(|| "page-cover".into())
        .absolute()
        .left(at)
        .top(y + stand.head)
        .child(bleed.picture((side, side)));
    let layer = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .bg(behind.tint)
        .child(over(bleed.made(UNDER)))
        .child(over(Some(cover.into_any_element())))
        .child(over(shade))
        .into_any_element();
    (Backing { layer, veil }, stand)
}

/// How large an artist's portrait is and how far down it begins, over a name `name` high. A name
/// of two lines takes its room from the portrait, which never runs into the words.
fn portrait(height: Pixels, name: Pixels) -> (Pixels, Pixels) {
    const TOP: Pixels = px(52.);
    let foot = height - HERO_UNDER_NAME - name - Space::M;
    let side = (height - px(290.)).min(foot - TOP).clamp(px(80.), px(240.));
    (side, TOP.min(foot - side))
}

/// Behind an artist: the banner, or the portrait in a circle, over its colours. The picture stays
/// where it is while the page scrolls over it, and dissolves into the colours. `name` is how high
/// the name over it is.
pub fn artist(
    bleed: &mut Bleed,
    room: Room,
    height: Pixels,
    name: Pixels,
    behind: &Behind,
    window: &mut Window,
    cx: &mut App,
) -> (Backing, Stand) {
    let width = room.width;
    let mut cover = if bleed.cut() == Cut::Circle {
        let (side, y) = portrait(height, name);
        fitted(((width - side) / 2., y), side, bleed.aspect())
    } else {
        banner(width, height, bleed.aspect())
    };
    cover.x += units(room.left);
    let shown = visibility(behind.scrolled, height);
    // While the artist loads there is still the cover of the album it was opened from. Its colours
    // fade out, but it has no place here itself, sharp or blurred.
    let has_picture = bleed.cut() != Cut::Page;
    // The colours let go of the picture as it does, or a blurred copy of it would stay behind.
    let stand = Stand {
        up: px(0.),
        head: px(0.),
        height: window.viewport_size().height,
        left: px(0.),
        width: window.viewport_size().width,
        kept: if has_picture { shown } else { 0. },
    };
    // A banner's foot is as wide as the page, and carried far it would be stripes behind the songs.
    stand.make(bleed, cover, cover.height * 0.6, window, cx);
    let place = |length: f64| px(length as f32);
    let picture = || {
        div()
            .absolute()
            .left(place(cover.x))
            .top(place(cover.y))
            .child(bleed.picture((place(cover.width), place(cover.height))))
    };
    let picture = (shown > 0. && has_picture).then_some((shown, &picture as _));
    (page(bleed, stand, behind, picture, window), stand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_follow_the_cover_until_it_has_gone() {
        let up =
            |scrolled| Stand::scrolled(px(scrolled), px(400.), px(800.), (px(0.), px(900.))).up;
        assert_eq!(up(0.), px(0.));
        // Pulled past its top the page takes them along, and there is always enough above.
        assert_eq!(up(-30.), px(-30.));
        assert_eq!(up(-500.), -HEAD);
        assert_eq!(up(101.5), px(101.5));
        assert_eq!(up(9000.), px(400.));
        // They still reach the window's foot then.
        assert_eq!(
            Stand::scrolled(px(9000.), px(400.), px(800.), (px(0.), px(900.))).height,
            HEAD + px(1200.)
        );
    }

    const INSETS: Insets = Insets {
        left: px(24.),
        right: px(24.),
    };

    /// A page over a picture's colours, scrolled some way.
    struct Page {
        art: Bleed,
        scrolled: Pixels,
        insets: Insets,
    }

    impl gpui::Render for Page {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let theme = Theme::new(true);
            let behind = Behind {
                scrolled: self.scrolled,
                tint: default_tint(),
                theme: &theme,
            };
            let (width, insets) = (window.viewport_size().width, self.insets);
            let (page, _) = if self.art.cut() == Cut::Page {
                collection(&mut self.art, insets, width, &behind, window, cx)
            } else {
                let room = Room {
                    left: px(0.),
                    width,
                };
                artist(&mut self.art, room, px(400.), px(63.), &behind, window, cx)
            };
            div().size_full().child(page.layer).children(page.veil)
        }
    }

    #[gpui::test]
    fn scrolling_never_makes_the_colours_again(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(Theme::new(true)));
        for cut in [Cut::Page, Cut::Foot] {
            let (page, cx) = cx.add_window_view(|_, _| Page {
                art: Bleed::holding(cut),
                scrolled: px(0.),
                insets: INSETS,
            });
            let mut to = |scrolled: f32| {
                // Longer than colours that did change would be kept for.
                std::thread::sleep(crate::bleed::FIELD_FRAME);
                page.update(cx, |page, cx| {
                    page.scrolled = px(scrolled);
                    cx.notify();
                });
                cx.run_until_parked();
                page.read_with(cx, |page, _| page.art.field_ids())
            };
            let first = to(0.);
            assert!(first[WITH].is_some());
            assert_eq!(first[UNDER].is_some(), cut == Cut::Page);
            // An artist's page needs its second colours from here on.
            let second = to(150.);
            assert_eq!(second[WITH], first[WITH]);
            assert!(second[WITHOUT].is_some());
            for scrolled in [170., 230., 900., 200., 0.] {
                assert_eq!(to(scrolled), second, "{cut:?} at {scrolled}");
            }
        }
    }

    #[gpui::test]
    fn the_sidebar_moves_the_colours_and_never_makes_them_again(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(Theme::new(true)));
        let (page, cx) = cx.add_window_view(|_, _| Page {
            art: Bleed::holding(Cut::Page),
            scrolled: px(0.),
            insets: INSETS,
        });
        let mut to = |left: f32| {
            std::thread::sleep(crate::bleed::FIELD_FRAME);
            page.update(cx, |page, cx| {
                page.insets.left = px(left);
                cx.notify();
            });
            cx.run_until_parked();
            page.read_with(cx, |page, _| page.art.field_ids())
        };
        let first = to(84.);
        assert!(first[WITH].is_some() && first[UNDER].is_some());
        for left in [90., 131.5, 200., 236., 120.] {
            assert_eq!(to(left), first, "with the page at {left}");
        }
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
    fn a_portrait_makes_room_for_a_name_of_two_lines() {
        // One line at the full size leaves it where it always was.
        assert_eq!(portrait(px(360.), px(63.)), (px(80.), px(52.)));
        assert_eq!(portrait(px(500.), px(63.)), (px(210.), px(52.)));
        for (height, name) in [(360., 96.), (400., 126.), (500., 126.), (620., 126.)] {
            let (side, y) = portrait(px(height), px(name));
            let words = px(height - name) - HERO_UNDER_NAME;
            assert!(
                y >= px(12.) && y + side < words,
                "{side} at {y} in {height}"
            );
        }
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

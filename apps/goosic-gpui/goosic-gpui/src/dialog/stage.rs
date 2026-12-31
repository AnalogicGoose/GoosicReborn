//! What the Changelog's words stand on: a release's wide picture, running into the page, and its
//! colours over the whole sheet (UI_DESIGN.md). It is the artist page's treatment, on a sheet.

use goosic_gpui_kit::{Radius, Theme};
use goosic_shell_support::artwork_field::Scene;
use goosic_shell_support::immersive::Cover;
use gpui::{div, prelude::*, px, App, Pixels, Size, Window};

use crate::bleed::Bleed;
use crate::page_art::default_tint;

/// The colours with the picture's place in them, and without.
const WITH: usize = 0;
const WITHOUT: usize = 1;

/// Where the picture lies on the sheet before anything is scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub sheet: Size<Pixels>,
    pub left: Pixels,
    pub top: Pixels,
    pub size: Size<Pixels>,
}

/// How much of the picture's place in the colours is left once the page has moved. The picture
/// leaves with the words, and a blurred copy of it must not stay behind them.
pub(super) fn kept(scrolled: Pixels, picture: Pixels) -> f32 {
    1. - (scrolled / (picture * 0.6).max(px(1.))).clamp(0., 1.)
}

/// Makes the colours, unless they are the ones held. Scrolling only fades between the two.
pub(super) fn make(bleed: &mut Bleed, place: Place, kept: f32, window: &mut Window, cx: &mut App) {
    let units = |length: Pixels| f64::from(f32::from(length));
    let scene = |strength| Scene {
        width: units(place.sheet.width),
        height: units(place.sheet.height),
        cover: Cover {
            x: units(place.left),
            y: units(place.top),
            width: units(place.size.width),
            height: units(place.size.height),
        },
        continues: units(place.sheet.height) * 0.6,
        words_x: None,
        controls_y: f64::MIN,
        plain: false,
        strength,
        seconds: 0.,
    };
    if kept > 0. {
        bleed.make(WITH, scene(1.), false, window, cx);
    }
    if kept < 1. {
        bleed.make(WITHOUT, scene(0.), false, window, cx);
    }
}

/// The colours over a whole sheet of `size`, dark enough everywhere for white words.
pub(super) fn colours(bleed: &Bleed, size: Size<Pixels>, kept: f32, theme: &Theme) -> gpui::Div {
    let layer = || div().absolute().top_0().left_0().size_full();
    let shade = if theme.increase_contrast { 0.55 } else { 0.32 };
    let with = (kept > 0.).then(|| bleed.made(WITH)).flatten();
    let without = (kept < 1.).then(|| bleed.made(WITHOUT)).flatten();
    div()
        .absolute()
        .top_0()
        .left_0()
        .w(size.width)
        .h(size.height)
        .child(
            layer()
                .rounded(Radius::POPOVER)
                .bg(bleed.tint(default_tint())),
        )
        .children(without.map(|colours| layer().child(colours)))
        .children(with.map(|colours| layer().opacity(kept).child(colours)))
        .child(
            layer()
                .rounded(Radius::POPOVER)
                .bg(gpui::black().opacity(shade)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colours_let_go_of_the_picture_before_it_has_left() {
        assert_eq!(kept(px(0.), px(300.)), 1.);
        assert_eq!(kept(px(-20.), px(300.)), 1.);
        assert_eq!(kept(px(90.), px(300.)), 0.5);
        assert_eq!(kept(px(180.), px(300.)), 0.);
        assert_eq!(kept(px(10.), px(0.)), 0.);
    }
}

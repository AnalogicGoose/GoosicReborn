//! What a page fades into as it scrolls up under the title bar, where the window's buttons and the
//! button that expands the sidebar stand.
//!
//! A plain page fades into its one colour, which the kit's `ScrollView` draws. Over artwork or a
//! photo there is no one colour, and GPUI cannot mask what scrolls. So what is behind the page is
//! drawn again over it in strips, each a little weaker than the one above. Drawn over nothing but
//! itself a strip changes nothing, so the band cannot be seen, only what goes into it.

use goosic_gpui_kit::scroll::{fades_for, TITLE_FADE_FROM};
use goosic_gpui_kit::Size;
use gpui::{div, prelude::*, px, AnyElement, Pixels};

/// How high each strip of the fade is: too low for the steps to be seen.
const STEP: Pixels = px(2.);

/// One of the things behind a page, over all of it, and how strongly it is drawn there.
pub type Sheet<'a> = (f32, &'a dyn Fn() -> AnyElement);

/// How strongly to draw each of `sheets` again, over themselves and what has scrolled over them,
/// so that `kept` of what scrolled still shows and the sheets look as they did. `sheets` are the
/// strengths they were drawn at, from the bottom, which is opaque.
fn strengths(sheets: &[f32], kept: f32) -> Vec<f32> {
    let mut again = vec![0.; sheets.len()];
    // How much of what is below still comes through: as first drawn, and as drawn again.
    let (mut through, mut through_again) = (1., 1.);
    for (sheet, again) in sheets.iter().zip(&mut again).rev() {
        let share = sheet * through * (1. - kept);
        *again = if through_again > 0. {
            (share / through_again).clamp(0., 1.)
        } else {
            0.
        };
        through *= 1. - sheet;
        through_again *= 1. - *again;
    }
    again
}

/// Where each strip is, how high, and how much of the page it lets through.
fn strips() -> Vec<(Pixels, Pixels, f32)> {
    let fade = Size::TITLE_BAR - TITLE_FADE_FROM;
    let count = (fade / STEP).round() as usize;
    let mut strips = vec![(px(0.), TITLE_FADE_FROM, 0.)];
    strips.extend((0..count).map(|at| {
        let kept = (at as f32 + 0.5) / count as f32;
        (TITLE_FADE_FROM + STEP * at as f32, STEP, kept)
    }));
    strips
}

/// The band for a page `scrolled` so far, or nothing while it rests at its top. `page` is the size
/// of what the sheets cover.
pub fn veil(scrolled: Pixels, page: gpui::Size<Pixels>, sheets: &[Sheet]) -> Option<AnyElement> {
    if !fades_for(-f32::from(scrolled), f32::MAX).start {
        return None;
    }
    let drawn: Vec<f32> = sheets.iter().map(|(strength, _)| *strength).collect();
    let strips = strips().into_iter().map(|(top, height, kept)| {
        let again = strengths(&drawn, kept);
        div()
            .absolute()
            .top(top)
            .left_0()
            .w_full()
            .h(height)
            .overflow_hidden()
            .child(
                // As large as the page, so that a picture is cut from its own place.
                div()
                    .absolute()
                    .top(-top)
                    .left_0()
                    .w(page.width)
                    .h(page.height)
                    .children(sheets.iter().zip(again).map(|((_, draw), strength)| {
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .opacity(strength)
                            .child(draw())
                    })),
            )
    });
    Some(
        div()
            .debug_selector(|| "title-veil".into())
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(Size::TITLE_BAR)
            .children(strips)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `sheets` of these shades over `under`.
    fn over(under: f32, shades: &[f32], strengths: &[f32]) -> f32 {
        shades
            .iter()
            .zip(strengths)
            .fold(under, |under, (shade, strength)| {
                under * (1. - strength) + shade * strength
            })
    }

    #[test]
    fn the_band_hides_what_scrolls_and_changes_nothing_else() {
        // A song's blurred cover, two of them in turn, a photo barely dimmed, and an artist.
        for (shades, drawn) in [
            (vec![0.1, 0.8, 0.1], vec![1., 1., 0.55]),
            (vec![0.1, 0.8, 0.3, 0.1], vec![1., 1., 0.4, 0.78]),
            (vec![0., 0.9, 0.], vec![1., 1., 0.]),
            (vec![0.2, 0.5, 0.7, 0., 0.9], vec![1., 1., 0.3, 0.2, 0.33]),
        ] {
            let page = over(0., &shades, &drawn);
            for (_, _, kept) in strips() {
                let again = strengths(&drawn, kept);
                assert!((over(page, &shades, &again) - page).abs() < 1e-4);
                let words = over(1., &shades, &again);
                assert!((words - (page + kept * (1. - page))).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn nothing_shows_behind_the_buttons_and_the_strips_meet() {
        let strips = strips();
        // A button's symbol is 16 points high in the middle of the bar.
        assert_eq!(strips[0].2, 0.);
        assert!(strips[0].1 >= Size::TITLE_BAR / 2. + px(8.));
        for pair in strips.windows(2) {
            assert_eq!(pair[0].0 + pair[0].1, pair[1].0);
            assert!(pair[0].2 < pair[1].2);
        }
        let last = strips.last().unwrap();
        assert_eq!(last.0 + last.1, Size::TITLE_BAR);
    }
}

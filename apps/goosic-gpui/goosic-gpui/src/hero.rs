//! An artist's picture and the colour their page takes from it (UI_DESIGN.md, the artist page).

use goosic_gpui_kit::Theme;
use goosic_protocol::ArtistHeader;
use goosic_shell_support::hero;
use gpui::{rgb, Hsla, Pixels};

use crate::bleed::Cut;

/// The page's colour until the picture gives it one (NativeMacCatalogSurface.swift).
const DEFAULT_TINT: u32 = 0x3d0d1f;
/// The colour is one average, so every sixteenth pixel each way is plenty.
const STRIDE: usize = 16;

/// Every sixteenth pixel of a BGRA picture as RGBA, with its size.
fn sampled(bgra: &[u8], width: usize, height: usize) -> (Vec<u8>, usize, usize) {
    let mut rgba = Vec::new();
    for y in (0..height).step_by(STRIDE) {
        for x in (0..width).step_by(STRIDE) {
            let at = (y * width + x) * 4;
            let Some(&[b, g, r, a]) = bgra.get(at..at + 4) else {
                return (Vec::new(), 0, 0);
            };
            rgba.extend([r, g, b, a]);
        }
    }
    (rgba, width.div_ceil(STRIDE), height.div_ceil(STRIDE))
}

/// The page colour a BGRA picture gives, or none for one that cannot be read.
pub fn page_tint(bgra: &[u8], width: usize, height: usize) -> Option<Hsla> {
    let (rgba, columns, rows) = sampled(bgra, width, height);
    hero::tint(&rgba, columns, rows).map(|[r, g, b]| rgb(u32::from_be_bytes([0, r, g, b])).into())
}

/// The picture an artist's page opens with: the banner, or else the portrait. Never a song's cover.
pub fn picture(header: &ArtistHeader) -> Option<(&str, Cut)> {
    let banner = header.banner.as_deref().map(|url| (url, Cut::Foot));
    banner.or_else(|| header.portrait.as_deref().map(|url| (url, Cut::Circle)))
}

/// A square picture of the artist: the portrait, or else a square of the banner, which the image
/// host crops itself, as it cropped the banner. Where it doesn't, whoever draws it has to.
pub fn portrait(header: &ArtistHeader) -> Option<String> {
    let banner = || header.banner.as_deref().map(crate::artwork::squared);
    header.portrait.clone().or_else(banner)
}

pub fn default_tint() -> Hsla {
    rgb(DEFAULT_TINT).into()
}

/// The dark theme over the artist's colour, with the listener's own accessibility choices.
pub fn page_theme(window: &Theme, tint: Hsla) -> Theme {
    let mut theme = Theme::new(true);
    theme.reduce_motion = window.reduce_motion;
    theme.reduce_transparency = window.reduce_transparency;
    theme.performance = window.performance;
    theme.increase_contrast = window.increase_contrast;
    theme.glass_tint = window.glass_tint;
    theme.colors.background = tint;
    // A grey made for a black page is hard to read on a coloured one.
    theme.colors.text_secondary = gpui::white().opacity(0.65);
    theme.colors.hairline = gpui::white().opacity(0.18);
    theme
}

/// A page over the listener's own photo, which is busier than a cover's colours.
pub fn photo_theme(window: &Theme, tint: Hsla) -> Theme {
    let mut theme = page_theme(window, tint);
    theme.colors.text_secondary = gpui::white().opacity(0.8);
    theme
}

/// How much of the picture still shows once `scrolled` of the hero has gone: it starts dissolving
/// at a third and is gone with the hero's foot.
pub fn visibility(scrolled: Pixels, height: Pixels) -> f32 {
    let progress = f32::from(scrolled) / f32::from(height).max(1.);
    1. - ((progress - 0.3) / 0.6).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn the_colour_is_read_from_a_picture_stored_blue_first() {
        let bgra = [10, 20, 30, 255].repeat(40 * 20);
        let (rgba, width, height) = sampled(&bgra, 40, 20);
        assert_eq!((width, height, rgba.len()), (3, 2, 24));
        assert_eq!(&rgba[..4], [30, 20, 10, 255]);
        assert!(hero::tint(&rgba, width, height).is_some());
        assert_eq!(sampled(&bgra, 40, 40), (Vec::new(), 0, 0));
    }

    #[test]
    fn an_artists_square_picture_is_the_portrait_or_a_square_of_the_banner() {
        let banner = "https://lh3.googleusercontent.com/b=w2880-h1200-p-l90-rj";
        let mut header = ArtistHeader::default();
        assert_eq!(portrait(&header), None);
        header.banner = Some(banner.into());
        assert_eq!(
            portrait(&header).unwrap(),
            "https://lh3.googleusercontent.com/b=w1080-h1080-p-l90-rj"
        );
        let own = "https://lh3.googleusercontent.com/p=w1080-h1080-p-l90-rj";
        header.portrait = Some(own.into());
        assert_eq!(portrait(&header).unwrap(), own);
    }

    #[test]
    fn the_picture_is_gone_when_the_hero_is() {
        assert_eq!(visibility(px(0.), px(400.)), 1.);
        assert_eq!(visibility(px(100.), px(400.)), 1.);
        assert_eq!(visibility(px(400.), px(400.)), 0.);
        assert_eq!(visibility(px(-50.), px(400.)), 1.);
    }
}

//! An artist's picture and the colour their page takes from it (UI_DESIGN.md, the artist page).
//!
//! The picture is held here, outside the page's covers, because the colour is sampled from its
//! pixels; a banner is large, so it is let go as soon as another page opens.

use std::sync::Arc;

use goosic_gpui_kit::Theme;
use goosic_protocol::ArtistHeader;
use goosic_shell_support::hero;
use gpui::{rgb, App, Hsla, ImgResourceLoader, Pixels, RenderImage, Resource, Window};

use crate::artwork::is_fetchable;

/// The page's colour until the picture gives it one (NativeMacCatalogSurface.swift).
const DEFAULT_TINT: u32 = 0x3d0d1f;
/// The colour is one average, so every sixteenth pixel each way is plenty.
const STRIDE: usize = 16;

pub struct Hero {
    url: String,
    pub portrait: bool,
    pub image: Option<Arc<RenderImage>>,
    tint: Option<Hsla>,
}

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

impl Hero {
    /// Holds the picture for `header`, or none, asking for it if it is not here yet. The window
    /// is drawn again when it arrives.
    pub fn show(
        hero: &mut Option<Hero>,
        header: Option<&ArtistHeader>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let wanted = header.and_then(|header| {
            let banner = header.banner.as_deref().map(|url| (url, false));
            banner.or_else(|| header.portrait.as_deref().map(|url| (url, true)))
        });
        if hero.as_ref().map(|hero| hero.url.as_str()) != wanted.map(|(url, _)| url) {
            if let Some(image) = hero.take().and_then(|old| old.image) {
                cx.drop_image(image, Some(window));
            }
            *hero = wanted.map(|(url, portrait)| Hero {
                url: url.into(),
                portrait,
                image: None,
                tint: None,
            });
        }
        let Some(hero) = hero else { return };
        if hero.image.is_some() || !is_fetchable(&hero.url) {
            return;
        }
        let resource = Resource::Uri(hero.url.clone().into());
        if let Some(Ok(image)) = window.use_asset::<ImgResourceLoader>(&resource, cx) {
            cx.remove_asset::<ImgResourceLoader>(&resource);
            let size = image.size(0);
            let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
            let (rgba, columns, rows) = sampled(image.as_bytes(0).unwrap_or(&[]), width, height);
            hero.tint = hero::tint(&rgba, columns, rows)
                .map(|[r, g, b]| rgb(u32::from_be_bytes([0, r, g, b])).into());
            hero.image = Some(image);
        }
    }

    pub fn tint(hero: Option<&Hero>) -> Hsla {
        hero.and_then(|hero| hero.tint)
            .unwrap_or_else(|| rgb(DEFAULT_TINT).into())
    }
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
    fn the_picture_is_gone_when_the_hero_is() {
        assert_eq!(visibility(px(0.), px(400.)), 1.);
        assert_eq!(visibility(px(100.), px(400.)), 1.);
        assert_eq!(visibility(px(400.), px(400.)), 0.);
        assert_eq!(visibility(px(-50.), px(400.)), 1.);
    }
}

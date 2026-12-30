//! An artist's picture and the colour their page takes from it (UI_DESIGN.md, the artist page).

use goosic_gpui_kit::Theme;
use goosic_protocol::ArtistHeader;
use goosic_shell_support::artwork_field::wants_dark_words;
use goosic_shell_support::hero;
use gpui::{rgb, Hsla, Pixels, Rgba};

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

/// The theme of a page over one colour, with the listener's own accessibility choices: light words, or
/// dark ones on a colour too light for them.
pub fn page_theme(window: &Theme, tint: Hsla) -> Theme {
    let words = Rgba::from(tint);
    coloured(window, tint, !wants_dark_words([words.r, words.g, words.b]))
}

/// The same, with the words already chosen: light ones where it is `dark`.
fn coloured(window: &Theme, tint: Hsla, dark: bool) -> Theme {
    let ink = if dark { gpui::white() } else { gpui::black() };
    let mut theme = window.with_appearance(dark);
    theme.colors.background = tint;
    // A grey made for a black page is hard to read on a coloured one.
    theme.colors.text_secondary = ink.opacity(quiet(ink, tint));
    theme.colors.hairline = ink.opacity(0.18);
    theme
}

/// The theme of what floats on glass over `page`, or over the window's own colour. Covers
/// pass under it, and a grey is lost on a bright one, so its quieter words are nearly as strong as the
/// others, or as strong as the page's are.
pub fn over_glass(window: &Theme, page: Option<Theme>) -> Theme {
    const QUIETER: f32 = 0.85;
    let mut theme = window.clone();
    let mut strength = QUIETER;
    if let Some(page) = page {
        theme = window.with_appearance(page.dark);
        theme.colors.background = page.colors.background;
        strength = strength.max(page.colors.text_secondary.a);
    }
    theme.colors.text_secondary = theme.colors.text_primary.opacity(strength);
    theme
}

/// How strongly the quieter words of a page are drawn in `ink` on `tint`: as quiet as they can be and
/// still be read. A strong colour leaves little between them and the others, and there they are nearly
/// as strong.
pub fn quiet(ink: Hsla, tint: Hsla) -> f32 {
    /// What small words need against what is behind them.
    const READS: f32 = 4.5;
    let light = |color: Rgba| {
        let [r, g, b] = [color.r, color.g, color.b].map(|channel| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (ink, tint) = (Rgba::from(ink), Rgba::from(tint));
    let behind = light(tint);
    let reads = |part: &f32| {
        let over = |ink: f32, tint: f32| tint + (ink - tint) * part;
        let words = light(Rgba {
            r: over(ink.r, tint.r),
            g: over(ink.g, tint.g),
            b: over(ink.b, tint.b),
            a: 1.,
        });
        words.max(behind) / words.min(behind) >= READS
    };
    let mut steps = (13..18).map(|step| step as f32 * 0.05);
    steps.find(reads).unwrap_or(0.9)
}

/// How strong the quieter words over a photo are.
const ON_A_PHOTO: f32 = 0.85;

/// A page over the listener's own photo, which is busier than a cover's colours. Its words are light
/// whatever the photo's colour is on the whole, with something darker behind them where it is bright.
pub fn photo_theme(window: &Theme, tint: Hsla, shade: Option<gpui::TextShade>) -> Theme {
    let mut theme = coloured(window, tint, true);
    theme.colors.text_secondary = gpui::white().opacity(ON_A_PHOTO);
    theme.words_shade = shade;
    theme
}

/// How dark the shade behind those words has to be on a part of the photo.
pub fn shade_on(part: Hsla) -> f32 {
    const MOST: f32 = 0.65;
    let reads = |shade: &f32| {
        let behind = part.blend(gpui::black().opacity(*shade));
        quiet(gpui::white(), behind) <= ON_A_PHOTO
    };
    let shade = (0..14).map(|step| step as f32 * 0.05).find(reads);
    // The shade is softer than this where the words end.
    (shade.unwrap_or(MOST) * 1.15).min(MOST)
}

/// The window's own theme over a picture made of a cover's colours. `behind` is the part of it the
/// words are hardest to read on, and a grey made for a plain page is not enough there.
pub fn over_colours(window: &Theme, behind: Hsla) -> Theme {
    let mut theme = window.clone();
    let ink = theme.colors.text_primary;
    theme.colors.text_secondary = ink.opacity(quiet(ink, behind));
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
    fn quiet_words_are_stronger_on_a_strong_colour() {
        let on = |color: u32| {
            let theme = page_theme(&Theme::new(true), rgb(color).into());
            theme.colors.text_secondary.a
        };
        assert!(on(0x101418) < 0.66);
        assert!(on(0xa02020) > 0.66, "{}", on(0xa02020));
        assert_eq!(on(0xe04848), 0.9, "white itself hardly reads there");
        assert!(on(0xf8f0b0) < 0.8);
    }

    #[test]
    fn words_on_a_photo_are_shaded_only_where_it_is_bright() {
        let shade = |part: u32| shade_on(rgb(part).into());
        assert_eq!(shade(0x584890), 0., "a calm part is left alone");
        assert!(shade(0xd0c080) > 0.3 && shade(0xffffff) > shade(0xb0a070));
        assert!(shade(0xffffff) <= 0.65);
    }

    #[test]
    fn quiet_words_follow_the_cover_behind_the_page() {
        for (dark, easy, hard) in [(true, 0x201c1c, 0x8a7a50), (false, 0xf0f0f0, 0xb0a8b8)] {
            let on = |color: u32| {
                let theme = over_colours(&Theme::new(dark), rgb(color).into());
                theme.colors.text_secondary.a
            };
            assert!(on(hard) > on(easy), "{dark}: {} {}", on(hard), on(easy));
        }
    }

    #[test]
    fn words_on_glass_are_never_a_grey() {
        for dark in [true, false] {
            let window = Theme::new(dark);
            let own = over_glass(&window, None);
            assert_eq!(own.dark, dark);
            assert!(own.colors.text_secondary.a >= 0.85);
            assert_eq!(own.colors.background, window.colors.background);
            // A strong colour asks for more still, and what is behind the words is that colour.
            let red: Hsla = rgb(0xe04848).into();
            let over = over_glass(&window, Some(page_theme(&window, red)));
            assert!(over.dark && over.colors.text_secondary.a > 0.85);
            assert_eq!(over.colors.background, red);
            let pale: Hsla = rgb(0xf8f0b0).into();
            assert!(!over_glass(&window, Some(page_theme(&window, pale))).dark);
            // A photo's words are light on any photo.
            assert!(photo_theme(&window, pale, None).dark);
            assert!(over_glass(&window, Some(photo_theme(&window, pale, None))).dark);
        }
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

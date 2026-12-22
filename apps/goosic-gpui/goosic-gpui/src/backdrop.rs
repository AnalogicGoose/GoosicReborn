//! The playing song's cover, blurred, behind the page and the full player
//! (`ArtworkBackdropRenderer`). It is blurred once for each song into a small picture that is then
//! stretched, so scrolling and resizing cost no more than drawing one image.

use std::sync::Arc;
use std::time::Instant;

use goosic_gpui_kit::{Motion, Theme};
use gpui::{
    div, img, prelude::*, relative, AnyElement, App, Hsla, ImgResourceLoader, ObjectFit,
    RenderImage, Resource, Window,
};

use crate::artwork::sized_artwork_url;

/// How strongly the page's own colour lies over the picture, so text stays readable. Under dark
/// text a dark cover needs more of it than the Mac's 0.55, whose text is vibrant.
pub fn tint(dark: bool) -> f32 {
    if dark {
        0.55
    } else {
        0.78
    }
}

/// The picture's edge once blurred. It holds no detail, so more would only be more to draw.
pub const EDGE: usize = 64;
/// The blur's reach, as a part of the picture.
const SIGMA: f32 = 0.08;

/// How far the drifting picture reaches past each edge, as a part of the window, and how much of
/// that it moves by.
const PAST: f32 = 0.22;
const DRIFTS: f32 = 0.2;

#[derive(Default)]
pub struct Backdrop {
    url: Option<String>,
    image: Option<Arc<RenderImage>>,
    /// The last song's, until the next has faded in over it.
    before: Option<Arc<RenderImage>>,
    changed: Option<Instant>,
    /// How far the change has come.
    part: f32,
    /// Graded for the full player.
    vivid: bool,
}

impl Backdrop {
    /// The full player's: the cover's own colours at their full depth, none so bright that white
    /// text over it cannot be read.
    pub fn vivid() -> Self {
        Self {
            vivid: true,
            ..Self::default()
        }
    }

    /// Holds the blurred cover for `url`, asking for the cover when it is not here yet. The window
    /// is drawn again once it arrives, and the last one stays until then.
    pub fn show(&mut self, url: Option<&str>, window: &mut Window, cx: &mut App) {
        let wanted = url.and_then(|url| sized_artwork_url(url, 226));
        if self.url != wanted {
            if let Some(old) = self.image.take() {
                if let Some(older) = self.before.replace(old) {
                    cx.drop_image(older, Some(window));
                }
            }
            self.changed = wanted.is_none().then(Instant::now);
            self.url = wanted;
        }
        if let Some(url) = self.url.clone().filter(|_| self.image.is_none()) {
            let resource = Resource::Uri(url.into());
            if let Some(Ok(cover)) = window.use_asset::<ImgResourceLoader>(&resource, cx) {
                cx.remove_asset::<ImgResourceLoader>(&resource);
                let size = cover.size(0);
                let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
                self.image = blurred(cover.as_bytes(0).unwrap_or(&[]), width, height)
                    .map(|pixels| if self.vivid { graded(pixels) } else { pixels })
                    .and_then(|pixels| image::RgbaImage::from_raw(EDGE as u32, EDGE as u32, pixels))
                    .map(|picture| Arc::new(RenderImage::new(vec![image::Frame::new(picture)])));
                self.changed = Some(Instant::now());
            }
        }
        let still = cx.global::<Theme>().reduce_motion;
        self.part = 0.;
        if let Some(changed) = self.changed {
            match Motion::Backdrop
                .progress(changed.elapsed())
                .filter(|_| !still)
            {
                Some(part) => {
                    self.part = part;
                    window.request_animation_frame();
                }
                None => {
                    self.part = 1.;
                    if let Some(old) = self.before.take() {
                        cx.drop_image(old, Some(window));
                    }
                }
            }
        }
    }

    /// The picture over all of its parent, under `tint`. `drift` is how far round it has gone:
    /// the colours wander, and at 0 they rest.
    pub fn layer(&self, tint: Hsla, drift: Option<f32>) -> Option<AnyElement> {
        let whole = || div().absolute().top_0().left_0().size_full();
        let still = |image: &Arc<RenderImage>| {
            img(image.clone())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Fill)
        };
        let wanders = |image: &Arc<RenderImage>, (x, y): (f32, f32)| {
            still(image)
                .left(relative(x * DRIFTS - PAST))
                .top(relative(y * DRIFTS - PAST))
                .w(relative(1. + 2. * PAST))
                .h(relative(1. + 2. * PAST))
        };
        let draw = |image: &Arc<RenderImage>| match drift {
            None => whole().child(still(image)),
            // Two copies going round at different paces never line up the same way for long.
            Some(turn) => whole()
                .overflow_hidden()
                .child(wanders(image, (turn.sin(), (turn * 0.7).cos())))
                .child(wanders(image, ((turn * 1.3).cos(), -(turn * 0.9).sin())).opacity(0.5)),
        };
        // From nothing, or to nothing, the tint comes and goes with the picture.
        let shown = match (&self.before, &self.image) {
            (None, None) => return None,
            (None, Some(_)) => self.part,
            (Some(_), None) => 1. - self.part,
            (Some(_), Some(_)) => 1.,
        };
        Some(
            whole()
                .opacity(shown)
                .children(self.before.as_ref().map(draw))
                .children(self.image.as_ref().map(|image| {
                    let over = if self.before.is_some() { self.part } else { 1. };
                    draw(image).opacity(over)
                }))
                .child(whole().bg(tint))
                .into_any_element(),
        )
    }
}

/// More saturated, with lifted midtones and a limit on the brightest: the Mac's grade
/// (`NowPlayingArtworkTexture`), for pixels in blue, green, red order.
fn graded(mut pixels: Vec<u8>) -> Vec<u8> {
    for pixel in pixels.chunks_exact_mut(4) {
        let [blue, green, red] = [pixel[0], pixel[1], pixel[2]].map(f32::from);
        let luma = red * 0.2126 + green * 0.7152 + blue * 0.0722;
        for channel in &mut pixel[..3] {
            let strong = (luma + (f32::from(*channel) - luma) * 1.9).clamp(0., 255.);
            *channel = ((strong / 255.).powf(0.85) * 204.).round() as u8;
        }
    }
    pixels
}

/// A square, opaque, blurred copy of a picture of four-byte pixels, whatever their order.
pub fn blurred(pixels: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || pixels.len() < width * height * 4 {
        return None;
    }
    // Each small pixel is the average of the part of the cover it stands for.
    let mut small = vec![[0f32; 3]; EDGE * EDGE];
    for (at, pixel) in small.iter_mut().enumerate() {
        let span = |index: usize, of: usize| {
            let from = index * of / EDGE;
            from..((index + 1) * of / EDGE).max(from + 1)
        };
        let (rows, columns) = (span(at / EDGE, height), span(at % EDGE, width));
        let count = (rows.len() * columns.len()) as f32;
        for y in rows {
            for x in columns.clone() {
                let from = (y * width + x) * 4;
                for (sum, byte) in pixel.iter_mut().zip(&pixels[from..from + 3]) {
                    *sum += *byte as f32 / count;
                }
            }
        }
    }
    let sigma = EDGE as f32 * SIGMA;
    let reach = (sigma * 3.).ceil() as isize;
    let weights: Vec<f32> = (-reach..=reach)
        .map(|d| (-((d * d) as f32) / (2. * sigma * sigma)).exp())
        .collect();
    let total: f32 = weights.iter().sum();
    let pass = |from: &[[f32; 3]], step: (isize, isize)| -> Vec<[f32; 3]> {
        let last = EDGE as isize - 1;
        (0..EDGE * EDGE)
            .map(|at| {
                let (x, y) = ((at % EDGE) as isize, (at / EDGE) as isize);
                let mut sum = [0f32; 3];
                for (weight, d) in weights.iter().zip(-reach..=reach) {
                    // The edge goes on past itself, or the picture would darken towards it.
                    let x = (x + d * step.0).clamp(0, last) as usize;
                    let y = (y + d * step.1).clamp(0, last) as usize;
                    for (sum, part) in sum.iter_mut().zip(from[y * EDGE + x]) {
                        *sum += part * weight / total;
                    }
                }
                sum
            })
            .collect()
    };
    let soft = pass(&pass(&small, (1, 0)), (0, 1));
    Some(
        soft.iter()
            .flat_map(|[a, b, c]| [a.round() as u8, b.round() as u8, c.round() as u8, 255])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blur_keeps_a_flat_colour_and_mixes_two() {
        let flat = [10, 20, 30, 255].repeat(100 * 100);
        let soft = blurred(&flat, 100, 100).unwrap();
        assert!(soft.chunks(4).all(|pixel| pixel == [10, 20, 30, 255]));

        let halves: Vec<u8> = (0..100 * 100)
            .flat_map(|at| {
                if at % 100 < 50 {
                    [0, 0, 0, 255]
                } else {
                    [200, 200, 200, 255]
                }
            })
            .collect();
        let soft = blurred(&halves, 100, 100).unwrap();
        let row = &soft[..EDGE * 4];
        assert!(row[0] < 10 && row[(EDGE - 1) * 4] > 190);
        assert!((80..120).contains(&row[EDGE / 2 * 4]));
    }

    #[test]
    fn a_grade_keeps_white_text_readable_and_greys_grey() {
        assert_eq!(graded(vec![255, 255, 255, 255]), [204, 204, 204, 255]);
        let red = graded(vec![60, 60, 180, 255]);
        assert!(red[2] > 180 && red[0] < 60, "stronger than it was: {red:?}");
    }

    #[test]
    fn a_picture_that_is_not_all_there_is_not_drawn() {
        assert!(blurred(&[0; 12], 4, 4).is_none());
        assert!(blurred(&[], 0, 0).is_none());
    }
}

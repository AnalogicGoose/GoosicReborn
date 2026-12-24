//! The full player's cover, which has no frame: towards its edges it loses its detail and then
//! itself, into the artwork's colours behind it. GPUI cannot mask a picture, so the edges are drawn
//! into a copy of it, once for each song and away from the window's thread. The colours are the
//! same cover's, moving (`artwork_field`), and at the cover's edge they are its own.

use std::sync::Arc;
use std::time::{Duration, Instant};

use goosic_gpui_kit::{Motion, Theme};
use goosic_shell_support::artwork_field::{compose, Scene, Texture};
use gpui::{
    div, img, prelude::*, relative, AnyElement, Context, ImgResourceLoader, ObjectFit, Pixels,
    RenderImage, Resource, Task, Window,
};

use crate::artwork::sized_artwork_url;

/// Request and retain at most this many pixels along the longest edge.
const LONGEST: u32 = 1080;
/// How many pixels across the moving colours are made. They hold no detail.
const FIELD: usize = 112;
/// How often they are made again: they are soft and slow, and more could not be seen.
pub const FIELD_FRAME: Duration = Duration::from_millis(33);

struct Pictures {
    cover: Arc<RenderImage>,
    colors: Texture,
}

struct Field {
    picture: Arc<RenderImage>,
    made: Instant,
    scene: Scene,
    part: f32,
    cover_id: gpui::ImageId,
}

#[derive(Default)]
pub struct Bleed {
    url: Option<String>,
    now: Option<Pictures>,
    /// The last song's, until the next has come in over it.
    before: Option<Pictures>,
    changed: Option<Instant>,
    part: f32,
    aspect: f64,
    baking: Option<Task<()>>,
    /// The colours as last made, and when.
    field: Option<Field>,
}

impl Bleed {
    pub fn has_motion(&self) -> bool {
        self.now
            .iter()
            .chain(&self.before)
            .any(|pictures| !pictures.colors.is_black())
    }

    /// Width over height, square until the picture is known.
    pub fn aspect(&self) -> f64 {
        if self.aspect > 0. {
            self.aspect
        } else {
            1.
        }
    }

    /// Asks for `url`'s picture when it is not the one held. `of` finds this again in its view.
    pub fn show<V: 'static>(
        &mut self,
        url: Option<&str>,
        of: fn(&mut V) -> &mut Bleed,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let wanted = url.and_then(|url| sized_artwork_url(url, LONGEST));
        if self.url != wanted {
            let old = self.now.take();
            if let Some(old) = old {
                release(self.before.replace(old), window, cx);
            }
            self.changed = wanted.is_none().then(Instant::now);
            self.url = wanted;
            self.baking = None;
        }
        if let (Some(url), None, None) = (self.url.clone(), &self.now, &self.baking) {
            let resource = Resource::Uri(url.clone().into());
            if let Some(Ok(cover)) = window.use_asset::<ImgResourceLoader>(&resource, cx) {
                cx.remove_asset::<ImgResourceLoader>(&resource);
                self.baking = Some(cx.spawn(async move |this, cx| {
                    let baked = cx.background_spawn(async move { bake(&cover) }).await;
                    let _ = this.update(cx, |view, cx| {
                        let bleed = of(view);
                        if bleed.url.as_ref() != Some(&url) {
                            return;
                        }
                        if let Some((pictures, aspect)) = baked {
                            bleed.now = Some(pictures);
                            bleed.aspect = aspect;
                            bleed.changed = Some(Instant::now());
                        }
                        cx.notify();
                    });
                }));
            }
        }
        let still = cx.global::<Theme>().reduce_motion;
        self.part = 1.;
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
                    self.changed = None;
                    release(self.before.take(), window, cx);
                }
            }
        }
    }

    /// Lets the pictures go, for when the player is closed.
    pub fn rest(&mut self, window: &mut Window, cx: &mut gpui::App) {
        if self.url.is_some() {
            release(self.now.take(), window, cx);
            release(self.before.take(), window, cx);
            if let Some(field) = self.field.take() {
                cx.drop_image(field.picture, Some(window));
            }
            *self = Self::default();
        }
    }

    /// The colours behind everything, over all of their parent. While `moving` they are made again
    /// no more often than [`FIELD_FRAME`].
    pub fn field(
        &mut self,
        scene: Scene,
        moving: bool,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<AnyElement> {
        let (now, before) = (self.now.as_ref(), self.before.as_ref());
        let shown = match (now, before) {
            (None, None) => return None,
            (Some(_), None) => self.part,
            (None, Some(_)) if self.url.is_none() => 1. - self.part,
            _ => 1.,
        };
        if !self.has_motion() {
            if let Some(field) = self.field.take() {
                cx.drop_image(field.picture, Some(window));
            }
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::black())
                    .opacity(shown)
                    .into_any_element(),
            );
        }
        // A new cover of the same size still needs new colours, even with motion off.
        let cover_id = now.or(before)?.cover.id;
        let fresh = self.field.as_ref().is_some_and(|field| {
            field.cover_id == cover_id
                && ((moving && field.made.elapsed() < FIELD_FRAME)
                    || (field.scene == scene && field.part == self.part))
        });
        if !fresh {
            let rows = (FIELD as f64 * scene.height / scene.width.max(1.)).round();
            let rows = (rows as usize).clamp(16, FIELD * 2);
            let pixels = compose(
                now.map(|held| &held.colors),
                before.map(|held| &held.colors),
                self.part,
                scene,
                (FIELD, rows),
            );
            let picture = image::RgbaImage::from_raw(FIELD as u32, rows as u32, pixels)?;
            let picture = Arc::new(RenderImage::new(vec![image::Frame::new(picture)]));
            let field = Field {
                picture,
                made: Instant::now(),
                cover_id,
                scene,
                part: self.part,
            };
            if let Some(old) = self.field.replace(field) {
                cx.drop_image(old.picture, Some(window));
            }
        }
        let picture = &self.field.as_ref()?.picture;
        // Its outermost pixels would be blended with their neighbours in memory, so they lie
        // outside the window.
        let past = 1. / FIELD as f32;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .opacity(shown)
                .child(
                    img(picture.clone())
                        .absolute()
                        .left(relative(-past))
                        .top(relative(-past))
                        .w(relative(1. + 2. * past))
                        .h(relative(1. + 2. * past))
                        .object_fit(ObjectFit::Fill),
                )
                .into_any_element(),
        )
    }

    /// Keep the outgoing picture in proportion even when the next cover has a different shape.
    pub fn picture(&self, (width, height): (Pixels, Pixels)) -> AnyElement {
        let draw = |pictures: &Pictures| {
            img(pictures.cover.clone())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Contain)
        };
        let leaving = if self.now.is_some() || self.url.is_none() {
            1. - self.part
        } else {
            1.
        };
        div()
            .relative()
            .w(width)
            .h(height)
            .children(self.before.as_ref().map(|old| draw(old).opacity(leaving)))
            .children(self.now.as_ref().map(|new| draw(new).opacity(self.part)))
            .into_any_element()
    }
}

fn release(pictures: Option<Pictures>, window: &mut Window, cx: &mut gpui::App) {
    if let Some(pictures) = pictures {
        cx.drop_image(pictures.cover, Some(window));
    }
}

fn bake(cover: &RenderImage) -> Option<(Pictures, f64)> {
    let size = cover.size(0);
    let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
    let pixels = cover.as_bytes(0)?;
    let colors = Texture::new(pixels, width, height)?;
    let aspect = width as f64 / height as f64;
    let picture = dissolved(pixels, width as u32, height as u32, colors.is_black())?;
    let cover = Arc::new(RenderImage::new(vec![image::Frame::new(picture)]));
    Some((Pictures { cover, colors }, aspect))
}

/// Only soften the perimeter. Measure both axes in pixels so that a wide frame and a portrait
/// fade equally on all four sides. Start earlier in the corners to avoid a square outline.
fn dissolved(
    pixels: &[u8],
    width: u32,
    height: u32,
    black_border: bool,
) -> Option<image::RgbaImage> {
    let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, pixels)?;
    let mut picture = if width.max(height) > LONGEST {
        let scale = LONGEST as f32 / width.max(height) as f32;
        let resized = |edge: u32| ((edge as f32 * scale).round() as u32).max(1);
        image::imageops::resize(
            &source,
            resized(width),
            resized(height),
            image::imageops::FilterType::Triangle,
        )
    } else {
        image::RgbaImage::from_raw(width, height, pixels.to_vec())?
    };
    let (width, height) = picture.dimensions();
    let short = width.min(height) as f32;
    // Black artwork already matches the entire backdrop. A narrow blend keeps lettering
    // near the perimeter legible while hiding compression noise at the edge.
    let radius = if black_border { 0.08 } else { 0.28 } * short;
    let edge = |i: u32, size: u32| (radius - i.min(size - 1 - i) as f32).max(0.);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let dx = edge(x, width);
        let dy = edge(y, height);
        if dx == 0. && dy == 0. {
            continue;
        }
        let distance = radius - dx.hypot(dy);
        // Let the backdrop through a little earlier on black paper, while retaining
        // light details such as lettering printed close to the edge.
        let brightest = pixel[0].max(pixel[1]).max(pixel[2]);
        let dark = (1. - f32::from(brightest) / 64.).max(0.);
        let fade = if black_border {
            0.05
        } else {
            0.20 + 0.075 * dark
        };
        let feather = (short * fade).max(1.);
        let t = (distance / feather).clamp(0., 1.);
        let alpha = t * t * (3. - 2. * t);
        pixel[3] = (pixel[3] as f32 * alpha).round() as u8;
    }
    Some(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_center_stays_sharp_and_only_the_perimeter_dissolves() {
        let cover = [40, 80, 120, 255].repeat(200 * 200);
        let out = dissolved(&cover, 200, 200, false).unwrap();
        let (width, height) = out.dimensions();
        assert_eq!((width, height), (200, 200));
        let at = |x, y| out.get_pixel(x, y).0;
        for i in 0..width {
            assert_eq!(at(i, 0)[3], 0);
            assert_eq!(at(199, i)[3], 0);
            assert_eq!(at(i, 199)[3], 0);
            assert_eq!(at(0, i)[3], 0);
        }
        for i in 0..100 {
            assert_eq!(at(i, 100), at(199 - i, 100));
            assert_eq!(at(i, 100), at(100, i));
            assert!(at(i, 100)[3] <= at(i + 1, 100)[3]);
        }
        assert!(at(30, 100)[3] < 230, "the gradient reaches past 15 percent");
        assert_eq!(at(45, 154), [40, 80, 120, 255]);
        assert!(at(10, 10)[3] < at(10, 100)[3]);
    }

    #[test]
    fn black_edges_fade_before_the_lettering_and_preserve_source_transparency() {
        let mut data = [0, 0, 0, 255].repeat(100 * 100);
        data[(50 * 100 + 20) * 4] = 200;
        data[(50 * 100 + 50) * 4 + 3] = 120;
        let out = dissolved(&data, 100, 100, false).unwrap();
        assert!(out.get_pixel(79, 50)[3] < 220);
        assert_eq!(out.get_pixel(20, 50)[3], 255);
        assert_eq!(out.get_pixel(50, 50)[3], 120);
        data[(50 * 100 + 6) * 4] = 200;
        let black = dissolved(&data, 100, 100, true).unwrap();
        assert_eq!(black.get_pixel(6, 50)[3], 255);
        assert_eq!(black.get_pixel(0, 50)[3], 0);
        assert!(dissolved(&[0; 4], 9, 9, false).is_none());
    }

    #[test]
    fn portraits_keep_their_top_and_bottom_and_large_images_are_bounded() {
        let mut tall = [9, 9, 9, 255].repeat(100 * 300);
        tall[(12 * 100 + 50) * 4] = 200;
        tall[(287 * 100 + 50) * 4] = 230;
        let out = dissolved(&tall, 100, 300, false).unwrap();
        let (width, height) = out.dimensions();
        assert_eq!((width, height), (100, 300));
        assert_eq!(out.get_pixel(50, 12)[0], 200);
        assert_eq!(out.get_pixel(50, 287)[0], 230);
        let cover = [9, 9, 9, 255].repeat(1920 * 1080);
        for (w, h) in [(1920, 1080), (1080, 1920)] {
            let out = dissolved(&cover, w, h, false).unwrap();
            let (width, height) = out.dimensions();
            assert_eq!(width.max(height), LONGEST);
            assert_eq!(width.min(height), 608);
            assert_eq!(out.len(), (width * height * 4) as usize);
        }
    }
}

//! The full player's cover, which has no frame: towards its edges it loses its detail and then
//! itself, into the artwork's colours behind it. GPUI cannot mask a picture, so the edges are drawn
//! into a copy of it, once for each song and away from the window's thread.

use std::sync::Arc;
use std::time::Instant;

use goosic_gpui_kit::{Motion, Theme};
use goosic_shell_support::artwork::cover_aspect;
use goosic_shell_support::immersive::{DISSOLVES_ACROSS, DISSOLVES_ALONE, DISSOLVES_DOWN};
use gpui::{
    div, img, prelude::*, AnyElement, Context, ImgResourceLoader, ObjectFit, Pixels, RenderImage,
    Resource, Task, Window,
};

use crate::artwork::sized_artwork_url;
use crate::backdrop::{blurred, EDGE};

/// The widest copy, in pixels.
const WIDEST: usize = 960;
/// The edge asked of the image host.
const ASKED: u32 = 1080;

struct Pictures {
    /// Whole at the leading edge, for the window's corner.
    corner: Arc<RenderImage>,
    /// Dissolving on both sides, for the middle of the window.
    middle: Arc<RenderImage>,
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
}

impl Bleed {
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
        let wanted = url.and_then(|url| sized_artwork_url(url, ASKED));
        if self.url != wanted {
            let old = std::mem::replace(&mut self.now, None);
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
            *self = Self::default();
        }
    }

    /// The cover, `cornered` from 0 in the middle of the window to 1 in its corner.
    pub fn picture(&self, (width, height): (Pixels, Pixels), cornered: f32) -> AnyElement {
        let draw = |pictures: &Pictures| {
            let layer = |image: &Arc<RenderImage>, opacity: f32| {
                img(image.clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill)
                    .opacity(opacity)
            };
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when(cornered < 1., |cover| {
                    cover.child(layer(&pictures.middle, 1.))
                })
                .when(cornered > 0., |cover| {
                    cover.child(layer(&pictures.corner, cornered))
                })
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
        cx.drop_image(pictures.corner, Some(window));
        cx.drop_image(pictures.middle, Some(window));
    }
}

fn bake(cover: &RenderImage) -> Option<(Pictures, f64)> {
    let size = cover.size(0);
    let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
    let pixels = cover.as_bytes(0)?;
    let aspect = cover_aspect(width as f64, height as f64);
    let picture = |both| {
        let (pixels, width, height) = dissolved(pixels, width, height, both)?;
        let picture = image::RgbaImage::from_raw(width as u32, height as u32, pixels)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
    };
    Some((
        Pictures {
            corner: picture(false)?,
            middle: picture(true)?,
        },
        aspect,
    ))
}

fn smooth(from: f32, to: f32, at: f32) -> f32 {
    let part = ((at - from) / (to - from)).clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// A colour of a picture `width` across, between its pixels.
fn between(pixels: &[u8], width: usize, height: usize, x: f32, y: f32) -> [f32; 3] {
    let (x, y) = (
        x.clamp(0., (width - 1) as f32),
        y.clamp(0., (height - 1) as f32),
    );
    let (left, top) = (x as usize, y as usize);
    let (right, bottom) = ((left + 1).min(width - 1), (top + 1).min(height - 1));
    let (across, down) = (x - left as f32, y - top as f32);
    let one = |x: usize, y: usize, channel: usize| pixels[(y * width + x) * 4 + channel] as f32;
    std::array::from_fn(|channel| {
        let upper = one(left, top, channel) * (1. - across) + one(right, top, channel) * across;
        let lower =
            one(left, bottom, channel) * (1. - across) + one(right, bottom, channel) * across;
        upper * (1. - down) + lower * down
    })
}

/// The picture with its trailing side and its foot dissolved, and its leading side too for `both`:
/// first into a blurred copy of itself, then into nothing. A picture taller than it is wide keeps
/// its middle square.
fn dissolved(
    pixels: &[u8],
    width: usize,
    height: usize,
    both: bool,
) -> Option<(Vec<u8>, usize, usize)> {
    let soft = blurred(pixels, width, height)?;
    let shown = height.min(width);
    let above = (height - shown) / 2;
    let wide = width.min(WIDEST);
    let tall = (shown * wide / width).max(1);
    let step = width as f32 / wide as f32;
    let mut out = Vec::with_capacity(wide * tall * 4);
    let side = if both {
        DISSOLVES_ALONE
    } else {
        DISSOLVES_ACROSS
    } as f32;
    let foot = DISSOLVES_DOWN as f32;
    // A picture alone in the middle has an edge on either hand.
    let edge = |from: f32, at: f32| ((at - from) / (1. - from)).max(0.);
    for y in 0..tall {
        let down = (y as f32 + 0.5) / tall as f32;
        for x in 0..wide {
            let across = (x as f32 + 0.5) / wide as f32;
            let mut near = edge(side, across);
            if both {
                near = near.max(edge(side, 1. - across));
            }
            // Rounded where the two meet, so no corner shows.
            let near = near.hypot(edge(foot, down)).min(1.);
            let (from_x, from_y) = (
                (x as f32 + 0.5) * step - 0.5,
                (y as f32 + 0.5) * step - 0.5 + above as f32,
            );
            let mut color = between(pixels, width, height, from_x, from_y);
            let blur = smooth(0., 0.5, near);
            if blur > 0. {
                let scale = EDGE as f32;
                let gone = between(
                    &soft,
                    EDGE,
                    EDGE,
                    from_x / width as f32 * scale,
                    from_y / height as f32 * scale,
                );
                for (color, gone) in color.iter_mut().zip(gone) {
                    *color += (gone - *color) * blur;
                }
            }
            let alpha = 1. - smooth(0.12, 1., near);
            out.extend(color.map(|channel| channel.round() as u8));
            out.push((alpha * 255.).round() as u8);
        }
    }
    Some((out, wide, tall))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_is_whole_in_its_corner_and_gone_at_its_edges() {
        let cover = [40, 80, 120, 255].repeat(200 * 200);
        let (out, width, height) = dissolved(&cover, 200, 200, false).unwrap();
        assert_eq!((width, height), (200, 200));
        let at = |x: usize, y: usize| &out[(y * width + x) * 4..][..4];
        assert_eq!(at(0, 0), [40, 80, 120, 255]);
        assert_eq!(at(0, 100)[3], 255);
        assert_eq!(at(100, 100)[3], 255);
        assert!(at(199, 100)[3] < 4 && at(100, 199)[3] < 4 && at(199, 199)[3] == 0);

        let (out, ..) = dissolved(&cover, 200, 200, true).unwrap();
        assert!(out[(100 * 200) * 4 + 3] < 4, "its leading side goes too");
        assert_eq!(out[(100 * 200 + 100) * 4 + 3], 255);
    }

    #[test]
    fn a_large_cover_is_made_smaller_and_a_wide_one_keeps_its_shape() {
        let cover = [9, 9, 9, 255].repeat(1920 * 1080);
        let (out, width, height) = dissolved(&cover, 1920, 1080, false).unwrap();
        assert_eq!((width, height), (960, 540));
        assert_eq!(out.len(), 960 * 540 * 4);
        let tall = [9, 9, 9, 255].repeat(100 * 300);
        assert_eq!(dissolved(&tall, 100, 300, false).unwrap().2, 100);
        assert!(dissolved(&[0; 4], 9, 9, false).is_none());
    }
}

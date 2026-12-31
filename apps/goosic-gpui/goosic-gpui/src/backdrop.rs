//! The playing song's cover, blurred, behind the page
//! (`ArtworkBackdropRenderer`). It is blurred once for each song into a small picture that is then
//! stretched, so scrolling and resizing cost no more than drawing one image.

use std::sync::Arc;
use std::time::Instant;

use goosic_gpui_kit::{Motion, Theme};
use gpui::{
    div, img, prelude::*, relative, AnyElement, App, Hsla, ImgResourceLoader, ObjectFit, Pixels,
    RenderImage, Resource, Window,
};

use crate::artwork::sized_artwork_url;
use crate::artwork_attempt::{Attempt, Request, Scope};
use crate::veil::{veil, Sheet};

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
const EDGE: usize = 64;
/// The blur's reach, as a part of the picture.
const SIGMA: f32 = 0.08;

#[derive(Default)]
pub struct Backdrop {
    /// The validated source on the last draw, before resizing to the backdrop bucket.
    raw_url: Option<String>,
    url: Option<String>,
    attempt: Attempt,
    image: Option<Arc<RenderImage>>,
    /// Its darkest and its brightest part.
    ends: Option<[Hsla; 2]>,
    /// The last song's, until the next has faded in over it.
    before: Option<Arc<RenderImage>>,
    changed: Option<Instant>,
    /// How far the change has come.
    part: f32,
}

impl Backdrop {
    pub fn context(
        &mut self,
        scope: Scope,
        request: Request,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let allowed = scope.allowed();
        let failed = self.attempt.failed();
        if self.attempt.context(scope, request) {
            self.forget_source(failed, window, cx);
        }
        allowed
    }

    /// A custom browsing photo owns the layer completely. Retire hidden artwork now,
    /// rather than letting a previous recording's blur reappear when the photo is reset.
    pub fn show_browsing(
        &mut self,
        scope: Scope,
        request: Request,
        url: Option<&str>,
        custom: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let allowed = self.context(scope, request, window, cx);
        if !allowed || custom {
            self.rest(window, cx);
        } else {
            self.show(url, window, cx);
        }
    }

    fn forget_source(&mut self, failed: bool, window: &mut Window, cx: &mut App) {
        self.evict_failure(failed, cx);
        self.raw_url = None;
        self.url = None;
        self.drop_pixels(window, cx);
    }

    fn evict_failure(&self, failed: bool, cx: &mut App) {
        if let Some(url) = self.url.as_ref().filter(|_| failed) {
            cx.remove_asset::<ImgResourceLoader>(&Resource::Uri(url.clone().into()));
        }
    }

    fn drop_pixels(&mut self, window: &mut Window, cx: &mut App) {
        for image in [self.image.take(), self.before.take()]
            .into_iter()
            .flatten()
        {
            cx.drop_image(image, Some(window));
        }
        self.part = 0.;
        self.changed = None;
    }

    fn fail(&mut self, window: &mut Window, cx: &mut App) {
        self.attempt.fail();
        self.drop_pixels(window, cx);
    }

    /// Holds the blurred cover for `url`, asking for the cover when it is not here yet. The window
    /// is drawn again once it arrives, and the last one stays until then.
    pub fn show(&mut self, url: Option<&str>, window: &mut Window, cx: &mut App) {
        // The backdrop stays behind ordinary scrolling and resizing. The same validated
        // input can reuse its canonical URL rather than parsing and resizing each frame.
        if !matches!((self.raw_url.as_deref(), url), (Some(old), Some(new)) if old == new) {
            let wanted = url.and_then(|url| sized_artwork_url(url, 226));
            if url.is_some() && wanted.is_none() {
                self.evict_failure(self.attempt.failed(), cx);
                self.raw_url = None;
                self.url = None;
                self.fail(window, cx);
                return;
            }
            self.raw_url = url.map(str::to_owned);
            if self.url != wanted {
                self.evict_failure(self.attempt.failed(), cx);
                self.attempt.source_changed();
                if let Some(old) = self.image.take() {
                    if let Some(older) = self.before.replace(old) {
                        cx.drop_image(older, Some(window));
                    }
                }
                self.changed = wanted.is_none().then(Instant::now);
                self.url = wanted;
            }
        }
        if self.attempt.failed() {
            self.drop_pixels(window, cx);
            return;
        }
        if let Some(url) = self.url.as_ref().filter(|_| self.image.is_none()) {
            let resource = Resource::Uri(url.clone().into());
            match window.use_asset::<ImgResourceLoader>(&resource, cx) {
                Some(Ok(cover)) => {
                    cx.remove_asset::<ImgResourceLoader>(&resource);
                    let size = cover.size(0);
                    let (width, height) =
                        (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
                    let pixels = blurred(cover.as_bytes(0).unwrap_or(&[]), width, height);
                    self.ends = pixels.as_deref().and_then(ends);
                    self.image = pixels
                        .and_then(|pixels| {
                            image::RgbaImage::from_raw(EDGE as u32, EDGE as u32, pixels)
                        })
                        .map(|picture| {
                            Arc::new(RenderImage::new(vec![image::Frame::new(picture)]))
                        });
                    if self.image.is_none() {
                        self.fail(window, cx);
                        return;
                    }
                    self.changed = Some(Instant::now());
                }
                Some(Err(_)) => {
                    // Keep the failed asset cached for other views, but never keep
                    // the previous song's picture. Evict only on deliberate retry.
                    self.fail(window, cx);
                    return;
                }
                None => {} // Pending, in this same account only.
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

    /// When a different browsing layer owns the page, don't retain an old blurred
    /// picture that could reappear as a ghost after the custom layer is removed.
    pub fn rest(&mut self, window: &mut Window, cx: &mut App) {
        if self.url.is_some() || self.image.is_some() || self.before.is_some() {
            self.forget_source(self.attempt.failed(), window, cx);
            self.attempt.source_changed();
        }
    }

    /// The same as [`Self::layer`], again over what has scrolled under the title bar. `page` is the
    /// page's own colour, which shows through while a picture comes or goes.
    pub fn veil(
        &self,
        scrolled: Pixels,
        size: gpui::Size<Pixels>,
        page: Hsla,
        tint: Hsla,
    ) -> Option<AnyElement> {
        if self.attempt.failed() {
            return None;
        }
        let shown = self.shown()?;
        let flat = |colour: Hsla| move || div().size_full().bg(colour).into_any_element();
        let picture = |image: &Arc<RenderImage>| {
            let image = image.clone();
            move || stretched(&image).into_any_element()
        };
        let (under, over) = (flat(page), flat(Hsla { a: 1., ..tint }));
        let before = self.before.as_ref().map(picture);
        let image = self.image.as_ref().map(picture);
        let mut sheets: Vec<Sheet> = vec![(1., &under)];
        if let Some(before) = &before {
            sheets.push((shown, before));
        }
        if let Some(image) = &image {
            let part = if before.is_some() { self.part } else { 1. };
            sheets.push((shown * part, image));
        }
        sheets.push((shown * tint.a, &over));
        veil(scrolled, size, &sheets)
    }

    /// What the page's words are hardest to read on, while a picture is behind them: its brightest
    /// part under light words and its darkest under dark ones, as it is seen through `tint`.
    pub fn hardest(&self, tint: Hsla, dark: bool) -> Option<Hsla> {
        let shown = self.image.is_some() && !self.attempt.failed();
        let ends = self.ends.filter(|_| shown)?;
        Some(ends[usize::from(dark)].blend(tint))
    }

    /// From nothing, or to nothing, the tint comes and goes with the picture.
    fn shown(&self) -> Option<f32> {
        match (&self.before, &self.image) {
            (None, None) => None,
            (None, Some(_)) => Some(self.part),
            (Some(_), None) => Some(1. - self.part),
            (Some(_), Some(_)) => Some(1.),
        }
    }

    /// The picture over all of its parent, under `tint`.
    pub fn layer(&self, tint: Hsla) -> Option<AnyElement> {
        if self.attempt.failed() {
            return None;
        }
        let whole = || div().absolute().top_0().left_0().size_full();
        let draw = |image: &Arc<RenderImage>| whole().overflow_hidden().child(stretched(image));
        let shown = self.shown()?;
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

/// The picture over all of its parent and a little past every side of it, which the parent cuts off.
/// So few pixels over a whole window are each many wide, and the outer half of the last ones is mixed
/// with the nothing beyond the picture: left in the window, it is seen as a rim around it.
fn stretched(image: &Arc<RenderImage>) -> gpui::Img {
    /// How far past each side, as a part of the parent: one of the picture's own pixels.
    const PAST: f32 = 1. / (EDGE as f32 - 2.);
    img(image.clone())
        .absolute()
        .top(relative(-PAST))
        .left(relative(-PAST))
        .w(relative(1. + 2. * PAST))
        .h(relative(1. + 2. * PAST))
        .object_fit(ObjectFit::Fill)
}

/// The darkest and the brightest of these pixels, which are stored blue first.
fn ends(pixels: &[u8]) -> Option<[Hsla; 2]> {
    let light = |p: &&[u8]| 722 * p[0] as u32 + 7152 * p[1] as u32 + 2126 * p[2] as u32;
    let colour = |p: &[u8]| {
        let [b, g, r] = [p[0], p[1], p[2]].map(|c| f32::from(c) / 255.);
        Hsla::from(gpui::Rgba { r, g, b, a: 1. })
    };
    let all = || pixels.chunks_exact(4);
    Some([
        colour(all().min_by_key(light)?),
        colour(all().max_by_key(light)?),
    ])
}

/// A square, opaque, blurred copy of a picture of four-byte pixels, whatever their order.
fn blurred(pixels: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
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

    struct BackdropFixture {
        art: Backdrop,
        url: &'static str,
        request: u64,
        blocked: bool,
        custom: bool,
    }

    impl gpui::Render for BackdropFixture {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let scope = Scope::new(Some("synthetic-profile"), self.blocked);
            self.art.show_browsing(
                scope,
                Request::Track(self.request),
                Some(self.url),
                self.custom,
                window,
                cx,
            );
            div()
                .size_full()
                .children(self.art.layer(gpui::black().opacity(0.55)))
        }
    }

    struct Stretched(Arc<RenderImage>);

    impl gpui::Render for Stretched {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let picture = stretched(&self.0).debug_selector(|| "picture".into());
            div().relative().size_full().child(picture)
        }
    }

    #[gpui::test]
    fn the_pictures_own_edge_is_outside_the_window(cx: &mut gpui::TestAppContext) {
        let edge = EDGE as u32;
        let picture = image::RgbaImage::from_pixel(edge, edge, image::Rgba([255; 4]));
        let picture = Arc::new(RenderImage::new(vec![image::Frame::new(picture)]));
        let (_, cx) = cx.add_window_view(|_, _| Stretched(picture));
        for (width, height) in [(552., 560.), (1280., 800.), (3840., 2160.)] {
            cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
            cx.run_until_parked();
            let drawn = cx.debug_bounds("picture").unwrap();
            // Half of one of its pixels is mixed with what is beyond it.
            let (across, down) = (
                drawn.size.width / EDGE as f32,
                drawn.size.height / EDGE as f32,
            );
            assert!(drawn.left() <= -across / 2. && drawn.right() >= gpui::px(width) + across / 2.);
            assert!(drawn.top() <= -down / 2. && drawn.bottom() >= gpui::px(height) + down / 2.);
        }
    }

    #[gpui::test]
    fn failed_backdrop_retires_old_art_and_retries_only_on_request(cx: &mut gpui::TestAppContext) {
        use std::sync::atomic::Ordering;
        const OLD: &str = "https://lh3.googleusercontent.com/synthetic-old=s226";
        const NEXT: &str = "https://lh3.googleusercontent.com/synthetic-next=s226";
        const MALFORMED: &str = "https://lh3.googleusercontent.com/synthetic-malformed=s226";
        let (client, calls, mode) = crate::artwork::synthetic_artwork_client();
        cx.update(|cx| {
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
            cx.set_http_client(client);
        });
        let (page, cx) = cx.add_window_view(|_, _| {
            let mut art = Backdrop::default();
            art.attempt.context(
                Scope::new(Some("synthetic-profile"), false),
                Request::Track(1),
            );
            art.url = sized_artwork_url(OLD, 226);
            art.image = Some(Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::from_pixel(6, 6, image::Rgba([60, 25, 20, 255])),
            )])));
            art.part = 1.;
            art.changed = Some(Instant::now());
            BackdropFixture {
                art,
                url: OLD,
                request: 1,
                blocked: false,
                custom: false,
            }
        });
        page.update(cx, |page, cx| {
            page.url = NEXT;
            page.request = 2;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.attempt.failed());
            assert!(page.art.image.is_none() && page.art.before.is_none());
            assert!(page.art.layer(gpui::black()).is_none());
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        for _ in 0..12 {
            page.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        mode.store(1, Ordering::SeqCst);
        page.update(cx, |page, cx| {
            page.request = 3;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(!page.art.attempt.failed() && page.art.image.is_some());
            assert!(page.art.before.is_none());
            assert_eq!(page.art.part, 1.); // reduced motion, no old ghost
        });
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let (picture, serial) = page.read_with(cx, |page, _| {
            assert_eq!(page.art.raw_url.as_deref(), Some(NEXT));
            (
                page.art.image.as_ref().unwrap().clone(),
                page.art.attempt.serial(),
            )
        });
        // A redraw or another size of the same source must retain the decoded picture,
        // while a different raw URL still goes through the existing validation/size rule.
        const ALIAS: &str = "https://lh3.googleusercontent.com/synthetic-next=s320";
        for url in [NEXT, NEXT, ALIAS, ALIAS] {
            page.update(cx, |page, cx| {
                page.url = url;
                cx.notify();
            });
            cx.run_until_parked();
            page.read_with(cx, |page, _| {
                assert_eq!(page.art.raw_url.as_deref(), Some(url));
                assert_eq!(page.art.url.as_deref(), Some(NEXT));
                assert_eq!(page.art.attempt.serial(), serial);
                assert!(Arc::ptr_eq(page.art.image.as_ref().unwrap(), &picture));
            });
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        mode.store(2, Ordering::SeqCst);
        page.update(cx, |page, cx| {
            page.url = MALFORMED;
            page.request = 4;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.attempt.failed() && page.art.before.is_none())
        });
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        page.update(cx, |page, cx| {
            page.blocked = true;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.image.is_none() && page.art.before.is_none());
            assert!(page.art.raw_url.is_none());
        });
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[gpui::test]
    fn resetting_custom_browsing_never_reveals_the_previous_recording(
        cx: &mut gpui::TestAppContext,
    ) {
        use http_client::{AsyncBody, FakeHttpClient, Response};
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Mutex,
        };

        const OLD: &str = "https://lh3.googleusercontent.com/synthetic-before-photo=s226";
        const NEXT: &str = "https://lh3.googleusercontent.com/synthetic-after-photo=s226";
        let calls = Arc::new(AtomicUsize::new(0));
        let (ready, waiting) = futures::channel::oneshot::channel::<()>();
        let waiting = Arc::new(Mutex::new(Some(waiting)));
        let client = FakeHttpClient::create({
            let calls = calls.clone();
            move |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                let waiting = waiting
                    .lock()
                    .unwrap()
                    .take()
                    .expect("one synthetic request");
                async move {
                    // Hold the response until the test checks the neutral pending frame.
                    let _ = waiting.await;
                    let mut png = std::io::Cursor::new(Vec::new());
                    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                        64,
                        64,
                        image::Rgba([40, 80, 150, 255]),
                    ))
                    .write_to(&mut png, image::ImageFormat::Png)
                    .unwrap();
                    Ok(Response::builder()
                        .status(200)
                        .body(AsyncBody::from(png.into_inner()))?)
                }
            }
        });
        cx.update(|cx| {
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
            cx.set_http_client(client);
        });
        let (page, cx) = cx.add_window_view(|_, _| {
            let mut art = Backdrop::default();
            art.attempt.context(
                Scope::new(Some("synthetic-profile"), false),
                Request::Track(1),
            );
            art.url = sized_artwork_url(OLD, 226);
            art.image = Some(Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::from_pixel(6, 6, image::Rgba([60, 25, 20, 255])),
            )])));
            art.part = 1.;
            BackdropFixture {
                art,
                url: OLD,
                request: 1,
                blocked: false,
                custom: false,
            }
        });
        page.read_with(cx, |page, _| assert!(page.art.image.is_some()));
        page.update(cx, |page, cx| {
            page.custom = true;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.image.is_none() && page.art.before.is_none());
            assert!(page.art.url.is_none() && page.art.changed.is_none());
        });
        // Changing recordings while the custom photo owns the page loads no hidden art.
        page.update(cx, |page, cx| {
            page.url = NEXT;
            page.request = 2;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        page.update(cx, |page, cx| {
            page.custom = false;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(!page.art.attempt.failed());
            assert_eq!(page.art.url.as_deref(), Some(NEXT));
            assert!(page.art.image.is_none() && page.art.before.is_none());
            assert!(page.art.layer(gpui::black()).is_none());
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        ready.send(()).unwrap();
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.image.is_some() && page.art.before.is_none());
            assert_eq!(page.art.part, 1.);
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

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
    fn a_picture_that_is_not_all_there_is_not_drawn() {
        assert!(blurred(&[0; 12], 4, 4).is_none());
        assert!(blurred(&[], 0, 0).is_none());
    }
}

//! A cover with no frame, in the full player and at the top of a page: towards its edges it loses
//! its detail and then itself, into the artwork's colours behind it. GPUI cannot mask a picture, so the edges are drawn
//! into a copy of it, once for each song and away from the window's thread. The colours are the
//! same cover's, moving (`artwork_field`), and at the cover's edge they are its own.

use std::sync::Arc;
use std::time::{Duration, Instant};

use goosic_gpui_kit::{motion::blend, Motion, Radius, Theme};
use goosic_shell_support::artwork_field::{compose, Scene, Texture, UNDER_CONTROLS};
use gpui::{
    div, img, prelude::*, relative, AnyElement, Context, Hsla, ImgResourceLoader, ObjectFit,
    Pixels, RenderImage, Resource, Task, Window,
};

use crate::artwork::{is_fetchable, sized_artwork_url};
use crate::artwork_attempt::{Attempt, Request, Scope};
use crate::hero::page_tint;

/// Request and retain at most this many pixels along the longest edge.
const LONGEST: u32 = 1080;
/// The same for a cover on a page, which is much smaller than the player's.
const LONGEST_ON_PAGE: u32 = 720;
/// The same for a banner, which is as wide as the window. YouTube Music serves them at this size.
const LONGEST_BANNER: u32 = 2880;
/// How many pixels across the moving colours are made. They hold no detail.
const FIELD: usize = 112;
/// How many a sheet's are enlarged to. GPUI clips to rectangles alone, so the corners of a sheet's
/// colours are the picture's own, and nothing of it can lie outside them.
const SHEET_FIELD: u32 = 504;
/// How often they are made again: they are soft and slow, and more could not be seen.
pub const FIELD_FRAME: Duration = Duration::from_millis(33);

/// What becomes of a picture's edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cut {
    /// The head and sides fade away and the foot carries on, for the full player's cover.
    #[default]
    Edges,
    /// The whole picture is kept, and carries on past all four, for a cover on a page: it is
    /// smaller there, and a fade as wide as the player's would take too much of it.
    Whole,
    /// The same past its foot alone, for a banner that runs to the window's other edges.
    Foot,
    /// Past its head and its foot, for a picture across a sheet with rounded corners, which its
    /// colours have too.
    Sheet,
    /// Nothing: a portrait, drawn as a circle.
    Circle,
    /// Nothing either, until something is to be read over its foot, which then goes out of focus
    /// (`melting`): the mini player's cover, a square from edge to edge.
    Melt,
}

/// How much of the colours lies over what is above them, down the window: none of them at `from`,
/// and `most` of them from `to` on. Both are parts of its height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Veil {
    pub from: f32,
    pub to: f32,
    pub most: f32,
}

impl Veil {
    fn at(self, down: f32) -> f32 {
        self.most * smooth((down - self.from) / (self.to - self.from).max(f32::EPSILON))
    }
}

/// What is around the picture in its copy, in the copy's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Around {
    sides: u32,
    top: u32,
    foot: u32,
}

struct Pictures {
    cover: Arc<RenderImage>,
    around: Around,
    colors: Texture,
    /// The one colour a page takes from it.
    tint: Option<Hsla>,
    /// Its foot out of focus, for [`Cut::Melt`].
    melted: Option<Arc<RenderImage>>,
}

struct Field {
    picture: Arc<RenderImage>,
    made: Instant,
    scene: Scene,
    part: f32,
    cover_id: gpui::ImageId,
    veil: Option<Veil>,
}

#[derive(Default)]
pub struct Bleed {
    url: Option<String>,
    cut: Cut,
    now: Option<Pictures>,
    /// The last song's, until the next has come in over it.
    before: Option<Pictures>,
    changed: Option<Instant>,
    part: f32,
    aspect: f64,
    baking: Option<Task<()>>,
    /// Outcome and identity of the current presentation attempt.
    attempt: Attempt,
    /// The colours as last made, and when. A page that fades between two keeps both.
    fields: [Option<Field>; 2],
}

/// What stands on a cover or its colours is always white on dark. Everything else is as it was.
pub fn over_colours(outer: &Theme) -> Theme {
    let mut theme = Theme::new(true);
    theme.glass_tint = outer.glass_tint;
    theme.reduce_motion = outer.reduce_motion;
    theme.reduce_transparency = outer.reduce_transparency;
    theme.performance = outer.performance;
    theme.increase_contrast = outer.increase_contrast;
    // Over a picture grey is lost; white that lets a little of it through is not.
    theme.colors.text_secondary = gpui::white().opacity(0.74);
    theme.colors.text_tertiary = gpui::white().opacity(0.55);
    theme
}

impl Bleed {
    pub fn has_motion(&self) -> bool {
        !self.attempt.failed()
            && self
                .now
                .iter()
                .chain(&self.before)
                .any(|pictures| !pictures.colors.is_black())
    }

    /// Whether there is a picture to take colours from, now or on its way out.
    pub fn has_colours(&self) -> bool {
        !self.attempt.failed() && (self.now.is_some() || self.before.is_some())
    }

    pub fn cut(&self) -> Cut {
        self.cut
    }

    /// Whether the picture asked for will never come.
    pub fn failed(&self) -> bool {
        self.attempt.failed()
    }

    pub fn context(
        &mut self,
        scope: Scope,
        request: Request,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> bool {
        let allowed = scope.allowed();
        let failed = self.attempt.failed();
        if self.attempt.context(scope, request) {
            self.reset_source(failed, window, cx);
        }
        allowed
    }

    fn evict_failure(&self, failed: bool, cx: &mut gpui::App) {
        if self.cut != Cut::Sheet {
            if let Some(url) = self.url.as_ref().filter(|_| failed) {
                cx.remove_asset::<ImgResourceLoader>(&Resource::Uri(url.clone().into()));
            }
        }
    }

    fn drop_pixels(&mut self, window: &mut Window, cx: &mut gpui::App) {
        release(self.now.take(), window, cx);
        release(self.before.take(), window, cx);
        self.forget_fields(window, cx);
        self.aspect = 0.;
        self.part = 1.;
        self.changed = None;
        self.baking = None;
    }

    fn reset_source(&mut self, failed: bool, window: &mut Window, cx: &mut gpui::App) {
        self.evict_failure(failed, cx);
        self.url = None;
        self.drop_pixels(window, cx);
    }

    /// The colour a page takes from the picture, coming in with it over `base`.
    pub fn tint(&self, base: Hsla) -> Hsla {
        if self.attempt.failed() {
            return base;
        }
        let of = |pictures: &Option<Pictures>| {
            pictures.as_ref().and_then(|held| held.tint).unwrap_or(base)
        };
        if self.now.is_none() && self.url.is_some() {
            return of(&self.before);
        }
        blend(of(&self.before), of(&self.now), self.part)
    }

    /// Width over height, square until the picture is known.
    pub fn aspect(&self) -> f64 {
        if !self.attempt.failed() && self.aspect > 0. {
            self.aspect
        } else {
            1.
        }
    }

    /// Asks for `url`'s picture when it is not the one held. `of` finds this again in its view.
    pub fn show<V: 'static>(
        &mut self,
        url: Option<&str>,
        cut: Cut,
        of: fn(&mut V) -> &mut Bleed,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        if self.cut != cut {
            // The last picture would be drawn in the new one's shape while it left.
            self.rest(window, cx);
            self.cut = cut;
        }
        let wanted = url.and_then(|url| match cut {
            // A size is a square, which would crop a banner.
            Cut::Foot => is_fetchable(url).then(|| url.to_owned()),
            Cut::Edges | Cut::Circle => sized_artwork_url(url, LONGEST),
            Cut::Whole | Cut::Melt => sized_artwork_url(url, LONGEST_ON_PAGE),
            // Bundled: see `show_bundled`.
            Cut::Sheet => None,
        });
        if url.is_some() && wanted.is_none() {
            if !self.attempt.failed() || self.url.is_some() {
                self.reset_source(self.attempt.failed(), window, cx);
                self.attempt.source_changed();
                self.attempt.fail();
            }
            return;
        }
        self.want(wanted, window, cx);
        if !self.attempt.failed() {
            if let (Some(url), None, None) = (self.url.clone(), &self.now, &self.baking) {
                let resource = Resource::Uri(url.into());
                match window.use_asset::<ImgResourceLoader>(&resource, cx) {
                    Some(Ok(cover)) => {
                        cx.remove_asset::<ImgResourceLoader>(&resource);
                        self.bake_later(move || bake(&cover, cut), of, cx);
                    }
                    Some(Err(_)) => self.attempt.fail(),
                    None => {}
                }
            }
        }
        self.arrive(window, cx);
    }

    /// The same for a picture that comes with the app, by its name.
    pub fn show_bundled<V: 'static>(
        &mut self,
        (name, bytes): (&'static str, &'static [u8]),
        of: fn(&mut V) -> &mut Bleed,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.cut = Cut::Sheet;
        self.want(Some(name.to_owned()), window, cx);
        if self.now.is_none() && self.baking.is_none() && !self.attempt.failed() {
            self.bake_later(move || bake(&decoded(bytes)?, Cut::Sheet), of, cx);
        }
        self.arrive(window, cx);
    }

    fn want(&mut self, wanted: Option<String>, window: &mut Window, cx: &mut gpui::App) {
        if self.url != wanted {
            self.evict_failure(self.attempt.failed(), cx);
            self.attempt.source_changed();
            let old = self.now.take();
            if let Some(old) = old {
                release(self.before.replace(old), window, cx);
            }
            self.changed = wanted.is_none().then(Instant::now);
            self.url = wanted;
            self.baking = None;
        }
    }

    fn bake_later<V: 'static>(
        &mut self,
        make: impl FnOnce() -> Option<(Pictures, f64)> + Send + 'static,
        of: fn(&mut V) -> &mut Bleed,
        cx: &mut Context<V>,
    ) {
        let url = self.url.clone();
        let serial = self.attempt.serial();
        self.baking = Some(cx.spawn(async move |this, cx| {
            let baked = cx.background_spawn(async move { make() }).await;
            let _ = this.update(cx, |view, cx| {
                let bleed = of(view);
                if bleed.url != url || bleed.attempt.serial() != serial {
                    return;
                }
                if let Some((pictures, aspect)) = baked {
                    bleed.now = Some(pictures);
                    bleed.aspect = aspect;
                    bleed.changed = Some(Instant::now());
                } else {
                    bleed.attempt.fail();
                }
                cx.notify();
            });
        }));
    }

    /// How far the picture has come in over the last.
    fn arrive(&mut self, window: &mut Window, cx: &mut gpui::App) {
        if self.attempt.failed() {
            self.drop_pixels(window, cx);
            return;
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

    /// Lets the pictures go, for when the player is closed or another kind of page is shown. One on
    /// its way out has no address any more, and goes too.
    pub fn rest(&mut self, window: &mut Window, cx: &mut gpui::App) {
        if self.url.is_some()
            || self.now.is_some()
            || self.before.is_some()
            || self.attempt.failed()
        {
            self.reset_source(self.attempt.failed(), window, cx);
            self.attempt.source_changed(); // never accept a previous asynchronous bake after rest
            self.cut = Cut::default();
        }
    }

    fn forget_fields(&mut self, window: &mut Window, cx: &mut gpui::App) {
        for field in self.fields.iter_mut().filter_map(Option::take) {
            cx.drop_image(field.picture, Some(window));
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
        self.make(0, scene, moving, window, cx);
        self.made(0)
    }

    /// Makes the colours for `scene`, unless they are the ones held. That takes long enough to be
    /// felt when it is done for every frame, and gives every part of the window its pictures anew,
    /// so what only scrolls or fades moves or fades what was made. During any other change, such as
    /// a window being resized, they are made again as often as they are while they move.
    pub fn make(
        &mut self,
        at: usize,
        scene: Scene,
        moving: bool,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.make_veiled(at, scene, None, moving, window, cx);
    }

    /// The same colours, which let what is under them through as `veil` says.
    pub fn make_veiled(
        &mut self,
        at: usize,
        scene: Scene,
        veil: Option<Veil>,
        moving: bool,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        if !self.has_motion() {
            return self.forget_fields(window, cx);
        }
        let (now, before) = (self.now.as_ref(), self.before.as_ref());
        // A new cover of the same size still needs new colours, even with motion off.
        let Some(cover_id) = now.or(before).map(|held| held.cover.id) else {
            return;
        };
        // One cover's colours are the same however far it has come in.
        let part = if now.is_some() && before.is_some() {
            self.part
        } else {
            1.
        };
        if let Some(held) = self.fields[at]
            .as_ref()
            .filter(|held| held.cover_id == cover_id)
        {
            let same = held.scene == scene && held.part == part && held.veil == veil;
            if same || held.made.elapsed() < FIELD_FRAME {
                if !same && !moving {
                    window.request_animation_frame();
                }
                return;
            }
        }
        let rows = (FIELD as f64 * scene.height / scene.width.max(1.)).round();
        let rows = (rows as usize).clamp(16, FIELD * 2);
        let mut pixels = compose(
            now.map(|held| &held.colors),
            before.map(|held| &held.colors),
            part,
            scene,
            (FIELD, rows),
        );
        if let Some(veil) = veil {
            for (row, pixels) in pixels.chunks_exact_mut(FIELD * 4).enumerate() {
                let covers = veil.at((row as f32 + 0.5) / rows as f32);
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    pixel[3] = (f32::from(pixel[3]) * covers).round() as u8;
                }
            }
        }
        let Some(mut picture) = image::RgbaImage::from_raw(FIELD as u32, rows as u32, pixels)
        else {
            return;
        };
        if self.cut == Cut::Sheet {
            let tall = SHEET_FIELD * rows as u32 / FIELD as u32;
            let filter = image::imageops::FilterType::Triangle;
            picture = image::imageops::resize(&picture, SHEET_FIELD, tall, filter);
        }
        let field = Field {
            picture: Arc::new(RenderImage::new(vec![image::Frame::new(picture)])),
            made: Instant::now(),
            cover_id,
            scene,
            part,
            veil,
        };
        if let Some(old) = self.fields[at].replace(field) {
            cx.drop_image(old.picture, Some(window));
        }
    }

    /// The colours [`Self::make_veiled`] last made, over all of a parent whose corners are `corner`
    /// round. GPUI clips to rectangles alone, so there the corners are the picture's own.
    pub fn veiled(&self, at: usize, corner: Pixels) -> Option<AnyElement> {
        if corner <= gpui::px(0.) || !self.has_motion() {
            return self.made(at);
        }
        let picture = &self.fields[at].as_ref()?.picture;
        Some(
            img(picture.clone())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Fill)
                .rounded(corner)
                .into_any_element(),
        )
    }

    /// The colours [`Self::make`] last made, over all of their parent.
    pub fn made(&self, at: usize) -> Option<AnyElement> {
        if self.attempt.failed() {
            return None;
        }
        let shown = match (&self.now, &self.before) {
            (None, None) => return None,
            (Some(_), None) => self.part,
            (None, Some(_)) if self.url.is_none() => 1. - self.part,
            _ => 1.,
        };
        if !self.has_motion() {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::black())
                    .opacity(shown)
                    .into_any_element(),
            );
        }
        let picture = &self.fields[at].as_ref()?.picture;
        if self.cut == Cut::Sheet {
            return Some(
                img(picture.clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill)
                    .rounded(Radius::POPOVER)
                    .opacity(shown)
                    .into_any_element(),
            );
        }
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

    /// A [`Cut::Melt`] picture over all of the space, with its foot `melted` of the way out of
    /// focus. The corners are the space's.
    pub fn melting(
        &self,
        (width, height): (Pixels, Pixels),
        corners: gpui::Corners<Pixels>,
        melted: f32,
    ) -> AnyElement {
        let side = width.max(height);
        let draw = |picture: &Arc<RenderImage>, shown: f32| {
            img(picture.clone())
                .absolute()
                .left((width - side) / 2.)
                .top((height - side) / 2.)
                .size(side)
                .object_fit(ObjectFit::Fill)
                .rounded_tl(corners.top_left)
                .rounded_tr(corners.top_right)
                .rounded_bl(corners.bottom_left)
                .rounded_br(corners.bottom_right)
                .opacity(shown)
        };
        let both = |pictures: &Pictures, shown: f32| {
            let foot = pictures.melted.as_ref().filter(|_| melted > 0.);
            [
                Some(draw(&pictures.cover, shown)),
                foot.map(|foot| draw(foot, shown * melted)),
            ]
            .into_iter()
            .flatten()
        };
        let held = !self.attempt.failed();
        // The next comes in over the last, which only fades when nothing follows it.
        let leaving = if self.now.is_none() && self.url.is_none() {
            1. - self.part
        } else {
            1.
        };
        div()
            .relative()
            .w(width)
            .h(height)
            .overflow_hidden()
            .children(
                self.before
                    .iter()
                    .filter(|_| held)
                    .flat_map(|old| both(old, leaving)),
            )
            .children(
                self.now
                    .iter()
                    .filter(|_| held)
                    .flat_map(|new| both(new, self.part)),
            )
            .into_any_element()
    }

    /// The picture as large as fits the space, with what carries on past its edges lying outside it.
    /// The outgoing picture keeps its proportions even when the next has a different shape.
    pub fn picture(&self, (width, height): (Pixels, Pixels)) -> AnyElement {
        let draw = |pictures: &Pictures| {
            let around = pictures.around;
            let size = pictures.cover.size(0);
            let (wide, tall) = (size.width.0 as f32, size.height.0 as f32);
            let own_wide = (wide - (around.sides * 2) as f32).max(1.);
            let own_tall = (tall - (around.top + around.foot) as f32).max(1.);
            let scale = (width / own_wide).min(height / own_tall);
            img(pictures.cover.clone())
                .absolute()
                .left((width - scale * own_wide) / 2. - scale * around.sides as f32)
                .top((height - scale * own_tall) / 2. - scale * around.top as f32)
                .w(scale * wide)
                .h(scale * tall)
                .object_fit(ObjectFit::Fill)
                .when(self.cut == Cut::Circle, |picture| picture.rounded_full())
        };
        if self.attempt.failed() {
            return div().w(width).h(height).into_any_element();
        }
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
        if let Some(melted) = pictures.melted {
            cx.drop_image(melted, Some(window));
        }
    }
}

fn bake(cover: &RenderImage, cut: Cut) -> Option<(Pictures, f64)> {
    let size = cover.size(0);
    let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
    let pixels = cover.as_bytes(0)?;
    let colors = Texture::new(pixels, width, height)?;
    let aspect = width as f64 / height as f64;
    // A black surround stays black all the way down the page.
    let tint = if colors.is_black() {
        Some(gpui::black())
    } else {
        page_tint(pixels, width, height)
    };
    let (wide, tall) = (width as u32, height as u32);
    let mut around = Around::default();
    let picture = match cut {
        // Black carries on by itself.
        Cut::Edges | Cut::Whole if colors.is_black() => dissolved(pixels, wide, tall, BLACK)?,
        Cut::Edges => {
            let (picture, foot) = continued(pixels, wide, tall)?;
            around.foot = foot;
            picture
        }
        Cut::Whole => {
            let picture = bounded(pixels, wide, tall, LONGEST_ON_PAGE)?;
            let reach = (picture.width().min(picture.height()) as f32 * CARRIED) as u32;
            around = Around {
                sides: reach,
                top: reach,
                foot: reach,
            };
            carried(&picture, around)
        }
        Cut::Foot => {
            let picture = bounded(pixels, wide, tall, LONGEST_BANNER)?;
            let last = picture.height();
            around.foot = (last as f32 * CARRIED) as u32;
            shaded(carried(&picture, around), last)
        }
        Cut::Sheet => {
            let picture = bounded(pixels, wide, tall, LONGEST_BANNER)?;
            let of = |part: f32| (picture.height() as f32 * part) as u32;
            around.top = of(HEAD);
            around.foot = of(CARRIED);
            carried(&picture, around)
        }
        Cut::Circle => bounded(pixels, wide, tall, LONGEST)?,
        Cut::Melt => {
            let picture = bounded(pixels, wide, tall, LONGEST_ON_PAGE)?;
            // A video's picture is wider than it is high.
            let side = picture.width().min(picture.height());
            let (left, top) = ((picture.width() - side) / 2, (picture.height() - side) / 2);
            image::imageops::crop_imm(&picture, left, top, side, side).to_image()
        }
    };
    let melted = (cut == Cut::Melt)
        .then(|| Arc::new(RenderImage::new(vec![image::Frame::new(melted(&picture))])));
    let cover = Arc::new(RenderImage::new(vec![image::Frame::new(picture)]));
    Some((
        Pictures {
            cover,
            around,
            colors,
            tint,
            melted,
        },
        aspect,
    ))
}

/// A bundled picture as GPUI holds one, blue first.
fn decoded(bytes: &[u8]) -> Option<RenderImage> {
    let mut picture = image::load_from_memory(bytes).ok()?.into_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(RenderImage::new(vec![image::Frame::new(picture)]))
}

/// A copy no longer than `longest` along either edge.
fn bounded(pixels: &[u8], width: u32, height: u32, longest: u32) -> Option<image::RgbaImage> {
    if width.max(height) <= longest {
        return image::RgbaImage::from_raw(width, height, pixels.to_vec());
    }
    let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, pixels)?;
    let scale = longest as f32 / width.max(height) as f32;
    let resized = |edge: u32| ((edge as f32 * scale).round() as u32).max(1);
    Some(image::imageops::resize(
        &source,
        resized(width),
        resized(height),
        image::imageops::FilterType::Triangle,
    ))
}

fn smooth(part: f32) -> f32 {
    let part = part.clamp(0., 1.);
    part * part * (3. - 2. * part)
}

/// How far a picture carries on past its edges, as a part of its shorter side.
pub const CARRIED: f32 = 0.24;
/// The same past the head of a picture on a sheet, which is less than the bar above it.
pub const HEAD: f32 = 0.14;
/// The size of the most blurred copy a carried edge is made from. It holds no shapes.
const SOFTEST: u32 = 12;

/// How slowly the picture is walked back into while its edge is carried out. Straight out from the
/// edge alone would be stripes; as fast as a mirror would, a sleeve's frame or a face shows twice.
const DRAWN_OUT: i64 = 6;

/// Copies of a picture, each half the last and as much softer. The first is made in one step, however
/// large the picture, because none of it is ever seen sharp.
fn softened(picture: &image::RgbaImage) -> Vec<image::RgbaImage> {
    use image::imageops::{blur, resize, FilterType::Triangle};

    let mut copies = vec![blur(&reduced(picture), 1.)];
    while let Some(last) = copies
        .last()
        .filter(|last| last.width().min(last.height()) > SOFTEST)
    {
        let half = |edge: u32| (edge / 2).max(1);
        copies.push(blur(
            &resize(last, half(last.width()), half(last.height()), Triangle),
            1.,
        ));
    }
    copies
}

/// Where a cover that has something to be read over its foot begins to lose its detail, and where
/// it has lost it, as parts of its height.
const MELTS: (f32, f32) = (0.16, 0.5);
/// Where its head, which has buttons on it, stops being dimmed for them, in the same parts.
const DIMMED_HEAD: (f32, f32) = (0.17, 0.34);
/// The most light the melted foot has, of 255. White stands out from it by four and a half to one,
/// whatever the cover, and dark covers keep the light they have.
const MELTED_LIGHT: f32 = UNDER_CONTROLS;

/// The foot of a cover for white words: further and further out of focus on the way down, and no
/// lighter than they can be read on. The head keeps its detail, and is held to the same light.
fn melted(picture: &image::RgbaImage) -> image::RgbaImage {
    let copies = softened(picture);
    let (width, height) = picture.dimensions();
    let mut out = image::RgbaImage::new(width, height);
    let last = (copies.len() - 1) as f32;
    let across = width as usize * 4;
    for (y, row) in out.chunks_exact_mut(across).enumerate() {
        let down = (y as f32 + 0.5) / height as f32;
        let along = (down - MELTS.0) / (MELTS.1 - MELTS.0);
        let head = 1. - smooth((down - DIMMED_HEAD.0) / (DIMMED_HEAD.1 - DIMMED_HEAD.0));
        let part = smooth(along);
        // It takes over from the sharp cover while it still looks like it.
        let covers = smooth(along * 2.4).max(head);
        let dims = part.max(head);
        let softness = part * last * 0.85;
        let level = softness as usize;
        let between_copies = softness - level as f32;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let place = ((x as f32 + 0.5) / width as f32, down);
            let sharper = between(&copies[level], place);
            let softer = between(&copies[(level + 1).min(copies.len() - 1)], place);
            let color: [f32; 3] =
                std::array::from_fn(|i| sharper[i] + (softer[i] - sharper[i]) * between_copies);
            let light = color[0] * 0.0722 + color[1] * 0.7152 + color[2] * 0.2126;
            let held = (MELTED_LIGHT / light.max(1.)).min(0.9);
            let light = 1. + (held - 1.) * dims;
            for (channel, color) in pixel.iter_mut().zip(color) {
                *channel = (color * light).round().clamp(0., 255.) as u8;
            }
            pixel[3] = (covers * 255.).round() as u8;
        }
    }
    out
}

/// The whole picture, untouched, with its edges carried on into the space `around` it. What is
/// there is the outermost part of the picture, drawn out, so that nothing breaks off at the edge.
/// It goes out of focus at once and then fades away.
fn carried(picture: &image::RgbaImage, around: Around) -> image::RgbaImage {
    let (width, height) = picture.dimensions();
    let copies = softened(picture);
    // How far outside, as a part of the space there, and the place inside whose colour it has.
    let fold = |at: u32, before: u32, size: u32, after: u32| {
        let at = i64::from(at) - i64::from(before);
        let size = i64::from(size);
        let (out, inside) = if at < 0 {
            (-at as f32 / before as f32, (-at - 1) / DRAWN_OUT)
        } else if at >= size {
            let out = at - size + 1;
            (out as f32 / after as f32, size - 1 - (out - 1) / DRAWN_OUT)
        } else {
            (0., at)
        };
        (out, inside.clamp(0, size - 1) as u32)
    };
    let beyond = |(out_x, x): (f32, u32), (out_y, y): (f32, u32)| {
        let away = out_x.hypot(out_y);
        if away >= 1. {
            return [0; 4];
        }
        let place = (
            (x as f32 + 0.5) / width as f32,
            (y as f32 + 0.5) / height as f32,
        );
        // Which two copies are between them as soft as this.
        let softness = (1. - (1. - away).powi(3)) * copies.len() as f32;
        let level = (softness as usize).min(copies.len());
        let part = softness - level as f32;
        let of = |level: usize| match level {
            0 => picture.get_pixel(x, y).0.map(f32::from),
            level => between(&copies[level.min(copies.len()) - 1], place),
        };
        let (sharper, softer) = (of(level), of(level + 1));
        let mut pixel: [f32; 4] =
            std::array::from_fn(|i| sharper[i] + (softer[i] - sharper[i]) * part);
        pixel[3] *= 1. - smooth(away);
        pixel.map(|channel| channel.round() as u8)
    };
    let mut out =
        image::RgbaImage::new(width + around.sides * 2, height + around.top + around.foot);
    let across = out.width() as usize * 4;
    let own = around.sides as usize * 4..(around.sides + width) as usize * 4;
    let draw = |at: u32, row: &mut [u8]| {
        let down = fold(at, around.top, height, around.foot);
        let beside = down.0 == 0.;
        if beside {
            let from = down.1 as usize * own.len();
            row[own.clone()].copy_from_slice(&picture.as_raw()[from..from + own.len()]);
        }
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if !(beside && own.contains(&(x * 4))) {
                *pixel = beyond(fold(x as u32, around.sides, width, around.sides), down);
            }
        }
    };
    // A banner's foot is close to a million pixels, and the page waits for it. The rows are dealt
    // out one by one, since those of the picture itself are only copied.
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get().min(8));
    let mut dealt: Vec<Vec<(u32, &mut [u8])>> = (0..workers).map(|_| Vec::new()).collect();
    for (at, row) in out.chunks_exact_mut(across).enumerate() {
        dealt[at % workers].push((at as u32, row));
    }
    std::thread::scope(|scope| {
        for rows in dealt {
            scope.spawn(|| rows.into_iter().for_each(|(at, row)| draw(at, row)));
        }
    });
    out
}

/// A copy of about 256 pixels along the shorter side, and at most half the picture's size.
fn reduced(picture: &image::RgbaImage) -> image::RgbaImage {
    let (width, height) = picture.dimensions();
    let step = (width.min(height) / 256).max(2);
    // Four of the pixels each stands for are enough, as it is blurred next.
    let near = |at: u32, size: u32| {
        let from = at * step;
        [from, from + step / 2].map(|at| at.min(size - 1))
    };
    let size = |edge: u32| (edge / step).max(1);
    image::RgbaImage::from_fn(size(width), size(height), |x, y| {
        let mut sum = [0u32; 4];
        for y in near(y, height) {
            for x in near(x, width) {
                let pixel = picture.get_pixel(x, y).0;
                for (sum, channel) in sum.iter_mut().zip(pixel) {
                    *sum += u32::from(channel);
                }
            }
        }
        image::Rgba(sum.map(|sum| (sum / 4) as u8))
    })
}

/// A picture's colour at a place from 0 to 1, between its pixels.
fn between(picture: &image::RgbaImage, (x, y): (f32, f32)) -> [f32; 4] {
    let (width, height) = picture.dimensions();
    let near = |at: f32, size: u32| {
        let at = (at * size as f32 - 0.5).clamp(0., (size - 1) as f32);
        let first = at as u32;
        (first, (first + 1).min(size - 1), at.fract())
    };
    let (left, right, across) = near(x, width);
    let (top, bottom, down) = near(y, height);
    let at = |x, y| picture.get_pixel(x, y).0.map(f32::from);
    let corners = [
        at(left, top),
        at(right, top),
        at(left, bottom),
        at(right, bottom),
    ];
    std::array::from_fn(|i| {
        let [a, b, c, d] = corners.map(|corner| corner[i]);
        let (upper, lower) = (a + (b - a) * across, c + (d - c) * across);
        upper + (lower - upper) * down
    })
}

/// Darkens a banner towards its foot, at the row `foot`, and past it, for the white words there.
/// Faces are in its upper part, which stays as it is.
fn shaded(mut picture: image::RgbaImage, foot: u32) -> image::RgbaImage {
    let across = picture.width() as usize * 4;
    for (y, row) in picture.chunks_exact_mut(across).enumerate() {
        let light = 1. - 0.5 * smooth((y as f32 / foot as f32 - 0.3) / 0.55);
        if light >= 1. {
            continue;
        }
        let darker: [u8; 256] =
            std::array::from_fn(|channel| (channel as f32 * light).round() as u8);
        for pixel in row.as_chunks_mut::<4>().0 {
            for channel in &mut pixel[..3] {
                *channel = darker[usize::from(*channel)];
            }
        }
    }
    picture
}

/// How far in from its edges a picture fades, as parts of its shorter side.
#[derive(Clone, Copy)]
struct Fade {
    /// Where the corners begin to round.
    radius: f32,
    /// How wide the change is, and how much wider where the picture is dark.
    feather: f32,
    dark: f32,
}

const WIDE: Fade = Fade {
    radius: 0.42,
    feather: 0.32,
    dark: 0.075,
};
/// Black artwork already matches the entire backdrop. A narrow blend keeps lettering near the
/// perimeter legible while hiding compression noise at the edge.
const BLACK: Fade = Fade {
    radius: 0.08,
    feather: 0.05,
    dark: 0.,
};

/// How far the full player's cover carries on under its name and timeline, as a part of its
/// shorter side.
const CONTINUED: f32 = 0.36;
/// Where the foot begins to lose its light and then its detail, above the picture's last row, and
/// where the name over it can be read, just above that row. All are parts of the picture's shorter
/// side. The light goes slowly, or its loss is seen as a line across the cover.
const DIMMED: f32 = -0.58;
const SOFTENED: f32 = -0.18;
const HELD: f32 = -0.01;

/// The full player's cover, carried on past its foot the way a banner is, with its head and sides
/// fading away. The second number is how many rows lie below the picture.
fn continued(pixels: &[u8], width: u32, height: u32) -> Option<(image::RgbaImage, u32)> {
    let picture = bounded(pixels, width, height, LONGEST)?;
    let (width, height) = picture.dimensions();
    let short = width.min(height) as f32;
    let foot = (short * CONTINUED) as u32;
    let around = Around {
        foot,
        ..Around::default()
    };
    let mut out = carried(&picture, around);
    let copies = softened(&picture);
    let soft = &copies[2.min(copies.len() - 1)];
    let across = width as usize * 4;
    for (y, row) in out.chunks_exact_mut(across).enumerate() {
        let below = (y as f32 - height as f32) / short;
        let holds = smooth((below - DIMMED) / (HELD - DIMMED));
        if holds <= 0. {
            continue;
        }
        let blurs = smooth((below - SOFTENED) / (HELD - SOFTENED));
        // Below the picture, the soft copy is walked back into as the carried edge is.
        let past = (y as f32 + 0.5 - height as f32).max(0.);
        let down = (y as f32 + 0.5).min(height as f32 - past / DRAWN_OUT as f32) / height as f32;
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let under = between(soft, ((x as f32 + 0.5) / width as f32, down));
            for (channel, under) in pixel.iter_mut().zip(under).take(3) {
                let own = f32::from(*channel);
                *channel = (own + (under - own) * blurs).round() as u8;
            }
            // Blue first, as GPUI holds it.
            let light = f32::from(pixel[0]) * 0.0722
                + f32::from(pixel[1]) * 0.7152
                + f32::from(pixel[2]) * 0.2126;
            let held = (MELTED_LIGHT / light.max(1.)).min(1.);
            let scale = 1. + (held - 1.) * holds;
            for channel in &mut pixel[..3] {
                *channel = (f32::from(*channel) * scale).round() as u8;
            }
        }
    }
    feathered(&mut out, WIDE, true);
    Some((out, foot))
}

/// Only soften the perimeter. Measure both axes in pixels so that a wide frame and a portrait
/// fade equally on all sides. Start earlier in the corners to avoid a square outline.
fn dissolved(pixels: &[u8], width: u32, height: u32, fade: Fade) -> Option<image::RgbaImage> {
    let mut picture = bounded(pixels, width, height, LONGEST)?;
    feathered(&mut picture, fade, false);
    Some(picture)
}

/// Fades a picture's edges away. With `open_foot` the foot is left to what carries on there.
fn feathered(picture: &mut image::RgbaImage, fade: Fade, open_foot: bool) {
    let (width, height) = picture.dimensions();
    // A carried foot makes the copy taller than the picture it is measured by.
    let short = if open_foot {
        width.min((height as f32 / (1. + CONTINUED)).round() as u32)
    } else {
        width.min(height)
    } as f32;
    let radius = fade.radius * short;
    let edge = |i: u32, size: u32| (radius - i.min(size - 1 - i) as f32).max(0.);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let dx = edge(x, width);
        let dy = if open_foot {
            (radius - y as f32).max(0.)
        } else {
            edge(y, height)
        };
        if dx == 0. && dy == 0. {
            continue;
        }
        let distance = radius - dx.hypot(dy);
        // Let the backdrop through a little earlier on black paper, while retaining
        // light details such as lettering printed close to the edge.
        let brightest = pixel[0].max(pixel[1]).max(pixel[2]);
        let dark = (1. - f32::from(brightest) / 64.).max(0.);
        let feather = (short * (fade.feather + fade.dark * dark)).max(1.);
        let t = (distance / feather).clamp(0., 1.);
        let alpha = t * t * (3. - 2. * t);
        pixel[3] = (pixel[3] as f32 * alpha).round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page showing the picture at an address.
    struct Page {
        art: Bleed,
        wanted: (Option<&'static str>, Cut),
    }

    impl gpui::Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (url, cut) = self.wanted;
            self.art.show(url, cut, |page| &mut page.art, window, cx);
            self.art.picture((gpui::px(100.), gpui::px(100.)))
        }
    }

    #[gpui::test]
    fn an_album_cover_is_never_left_where_an_artist_s_banner_goes(cx: &mut gpui::TestAppContext) {
        const COVER: &str = "https://lh3.googleusercontent.com/cover=w544-h544";
        const BANNER: &str = "https://lh3.googleusercontent.com/banner=w2880-h1200";
        cx.update(|cx| cx.set_global(Theme::new(true)));
        let cover = RenderImage::new(vec![image::Frame::new(busy(64, 64))]);
        let (page, cx) = cx.add_window_view(|_, _| Page {
            art: Bleed {
                url: sized_artwork_url(COVER, LONGEST_ON_PAGE),
                cut: Cut::Whole,
                now: bake(&cover, Cut::Whole).map(|(pictures, _)| pictures),
                ..Default::default()
            },
            wanted: (Some(COVER), Cut::Whole),
        });
        page.read_with(cx, |page, _| assert!(page.art.now.is_some()));
        // The artist is asked for, and the cover starts to leave.
        page.update(cx, |page, cx| {
            page.wanted = (None, Cut::Whole);
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| assert!(page.art.before.is_some()));
        // The artist arrives before it has left.
        page.update(cx, |page, cx| {
            page.wanted = (Some(BANNER), Cut::Foot);
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.now.is_none() && page.art.before.is_none());
        });
    }

    struct FailurePage {
        art: Bleed,
        wanted: &'static str,
        request: u64,
        profile: &'static str,
        blocked: bool,
    }

    impl gpui::Render for FailurePage {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let allowed = self.art.context(
                Scope::new(Some(self.profile), self.blocked),
                Request::Track(self.request),
                window,
                cx,
            );
            self.art.show(
                allowed.then_some(self.wanted),
                Cut::Edges,
                |page| &mut page.art,
                window,
                cx,
            );
            self.art.picture((gpui::px(100.), gpui::px(100.)))
        }
    }

    #[gpui::test]
    fn failed_bleed_has_neutral_tint_and_no_cover_until_a_new_attempt(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::sync::atomic::Ordering;
        const OLD: &str = "https://lh3.googleusercontent.com/synthetic-old=w544-h544";
        const NEXT: &str = "https://lh3.googleusercontent.com/synthetic-next=w544-h544";
        let (client, calls, mode) = crate::artwork::synthetic_artwork_client();
        cx.update(|cx| {
            let mut theme = Theme::new(true);
            theme.reduce_motion = true;
            cx.set_global(theme);
            cx.set_http_client(client);
        });
        let (page, cx) = cx.add_window_view(|_, _| {
            let cover = RenderImage::new(vec![image::Frame::new(busy(64, 64))]);
            let mut art = Bleed {
                url: sized_artwork_url(OLD, LONGEST),
                cut: Cut::Edges,
                now: bake(&cover, Cut::Edges).map(|(pictures, _)| pictures),
                aspect: 2.,
                part: 1.,
                ..Default::default()
            };
            art.attempt.context(
                Scope::new(Some("synthetic-profile-a"), false),
                Request::Track(1),
            );
            FailurePage {
                art,
                wanted: OLD,
                request: 1,
                profile: "synthetic-profile-a",
                blocked: false,
            }
        });
        page.update(cx, |page, cx| {
            page.wanted = NEXT;
            page.request = 2;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.failed() && !page.art.has_colours() && !page.art.has_motion());
            assert!(page.art.before.is_none() && page.art.now.is_none());
            assert!(page.art.field_ids().iter().all(Option::is_none));
            assert_eq!(page.art.tint(gpui::black()), gpui::black());
            assert_eq!(page.art.aspect(), 1.);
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
            assert!(!page.art.failed() && page.art.now.is_some());
            assert!(page.art.before.is_none());
            assert_eq!(page.art.part, 1.);
        });
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        page.update(cx, |page, cx| {
            page.profile = "synthetic-profile-b";
            page.blocked = true;
            cx.notify();
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.art.before.is_none() && page.art.now.is_none());
            assert!(!page.art.has_colours());
        });
        assert_eq!(calls.load(Ordering::SeqCst), 2); // no network call through blocked scope
    }

    impl Bleed {
        /// One that holds a picture already.
        pub fn holding(cut: Cut) -> Self {
            let cover = RenderImage::new(vec![image::Frame::new(busy(64, 64))]);
            Self {
                url: Some("https://lh3.googleusercontent.com/cover".into()),
                cut,
                now: bake(&cover, cut).map(|(pictures, _)| pictures),
                part: 1.,
                ..Default::default()
            }
        }

        /// Which colours are held.
        pub fn field_ids(&self) -> [Option<gpui::ImageId>; 2] {
            self.fields
                .each_ref()
                .map(|field| field.as_ref().map(|field| field.picture.id))
        }
    }

    /// Every pixel different from its neighbours.
    fn busy(width: u32, height: u32) -> image::RgbaImage {
        image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([(x * 7 % 256) as u8, (y * 5 % 256) as u8, 90, 255])
        })
    }

    #[test]
    fn a_cover_on_a_page_is_kept_whole_and_carried_on_past_its_edges() {
        let cover = busy(100, 100);
        let around = Around {
            sides: 24,
            top: 24,
            foot: 24,
        };
        let out = carried(&cover, around);
        assert_eq!(out.dimensions(), (148, 148));
        for (x, y, pixel) in cover.enumerate_pixels() {
            assert_eq!(out.get_pixel(x + 24, y + 24), pixel);
        }
        for i in 0..148 {
            for (x, y) in [(i, 0), (0, i), (147, i), (i, 147)] {
                assert!(out.get_pixel(x, y)[3] < 3, "{x} {y}");
            }
        }
        // Nothing breaks off at the edge, and it only fades from there.
        assert!(out.get_pixel(23, 74)[3] > 245);
        assert!((1..24).all(|x| out.get_pixel(x, 74)[3] >= out.get_pixel(x - 1, 74)[3]));
        // The corners are rounded.
        assert_eq!(out.get_pixel(5, 5)[3], 0);
    }

    #[test]
    fn a_frame_around_a_cover_is_not_seen_twice() {
        let framed = image::RgbaImage::from_fn(200, 200, |x, y| {
            let frame = x.min(y).min(199 - x).min(199 - y) < 12;
            image::Rgba(if frame {
                [230, 230, 230, 255]
            } else {
                [20, 20, 20, 255]
            })
        });
        let around = Around {
            sides: 48,
            top: 48,
            foot: 48,
        };
        let out = carried(&framed, around);
        // Where a mirror would have the inside again, near enough to still be seen.
        assert!((20..48).all(|x| out.get_pixel(x, 148)[0] > 120));
    }

    #[test]
    fn a_plain_cover_carries_on_in_its_own_colour() {
        let plain = image::RgbaImage::from_pixel(60, 40, image::Rgba([40, 80, 120, 255]));
        let around = Around {
            sides: 9,
            top: 9,
            foot: 9,
        };
        let out = carried(&plain, around);
        assert!(out
            .pixels()
            .filter(|pixel| pixel[3] > 0)
            .all(|pixel| pixel.0[..3] == [40, 80, 120]));
    }

    #[test]
    fn a_banner_carries_on_past_its_foot_alone() {
        let banner = image::RgbaImage::from_pixel(48, 100, image::Rgba([200, 200, 200, 255]));
        let around = Around {
            foot: 24,
            ..Default::default()
        };
        let out = shaded(carried(&banner, around), 100);
        assert_eq!(out.dimensions(), (48, 124));
        for x in [0, 24, 47] {
            assert_eq!(out.get_pixel(x, 0).0, [200, 200, 200, 255]);
            assert_eq!(out.get_pixel(x, 30).0, [200, 200, 200, 255]);
            assert_eq!(out.get_pixel(x, 99)[3], 255);
            assert!(out.get_pixel(x, 123)[3] < 3);
            // Dark enough for the name, and no lighter below it.
            assert!(out.get_pixel(x, 75)[0] < 125);
            assert_eq!(out.get_pixel(x, 110)[0], 100);
        }
    }

    #[test]
    fn the_center_stays_sharp_and_only_the_perimeter_dissolves() {
        let cover = [40, 80, 120, 255].repeat(200 * 200);
        let out = dissolved(&cover, 200, 200, WIDE).unwrap();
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
        assert_eq!(at(72, 128), [40, 80, 120, 255]);
        assert!(at(10, 10)[3] < at(10, 100)[3]);
    }

    #[test]
    fn black_edges_fade_before_the_lettering_and_preserve_source_transparency() {
        let mut data = [0, 0, 0, 255].repeat(100 * 100);
        data[(50 * 100 + 20) * 4] = 200;
        data[(50 * 100 + 50) * 4 + 3] = 120;
        let out = dissolved(&data, 100, 100, WIDE).unwrap();
        // As far in on either side, lettering is seen better than the paper around it.
        assert!(out.get_pixel(20, 50)[3] > out.get_pixel(79, 50)[3] + 30);
        assert_eq!(out.get_pixel(40, 50)[3], 255);
        assert_eq!(out.get_pixel(50, 50)[3], 120);
        data[(50 * 100 + 6) * 4] = 200;
        let black = dissolved(&data, 100, 100, BLACK).unwrap();
        assert_eq!(black.get_pixel(6, 50)[3], 255);
        assert_eq!(black.get_pixel(0, 50)[3], 0);
        assert!(dissolved(&[0; 4], 9, 9, WIDE).is_none());
    }

    #[test]
    fn portraits_keep_their_top_and_bottom_and_large_images_are_bounded() {
        let mut tall = [9, 9, 9, 255].repeat(100 * 300);
        tall[(12 * 100 + 50) * 4] = 200;
        tall[(287 * 100 + 50) * 4] = 230;
        let out = dissolved(&tall, 100, 300, WIDE).unwrap();
        let (width, height) = out.dimensions();
        assert_eq!((width, height), (100, 300));
        assert_eq!(out.get_pixel(50, 12)[0], 200);
        assert_eq!(out.get_pixel(50, 287)[0], 230);
        let cover = [9, 9, 9, 255].repeat(1920 * 1080);
        for (w, h) in [(1920, 1080), (1080, 1920)] {
            let out = dissolved(&cover, w, h, WIDE).unwrap();
            let (width, height) = out.dimensions();
            assert_eq!(width.max(height), LONGEST);
            assert_eq!(width.min(height), 608);
            assert_eq!(out.len(), (width * height * 4) as usize);
        }
    }

    #[test]
    fn the_full_players_cover_carries_on_past_its_foot_and_is_dark_enough_there() {
        let white = [255, 255, 255, 255].repeat(200 * 200);
        let (out, foot) = continued(&white, 200, 200).unwrap();
        assert_eq!(foot, 72);
        assert_eq!(out.dimensions(), (200, 272));
        // The picture's head and both sides fade alike, and its foot does not break off.
        for i in 0..60 {
            assert_eq!(out.get_pixel(i, 100)[3], out.get_pixel(199 - i, 100)[3]);
        }
        assert_eq!(out.get_pixel(100, 0)[3], 0);
        assert_eq!(out.get_pixel(100, 199)[3], 255);
        assert!(out.get_pixel(100, 210)[3] > 200);
        assert!(out.get_pixel(100, 271)[3] < 3);
        assert_eq!(out.get_pixel(100, 80)[0], 255);
        // Its light goes a little with every row, so none of them is seen as a line.
        for y in 80..199 {
            let (row, next) = (out.get_pixel(100, y)[1], out.get_pixel(100, y + 1)[1]);
            assert!(next <= row && row - next <= 3, "{y}: {row} {next}");
        }
        for y in 224..272 {
            assert!(f32::from(out.get_pixel(100, y)[1]) <= MELTED_LIGHT + 1.);
        }
    }

    #[test]
    fn a_melted_cover_is_dark_enough_for_white_words_at_its_foot_and_buttons_at_its_head() {
        for light in [0, 128, 255] {
            let cover =
                image::RgbaImage::from_pixel(300, 300, image::Rgba([light, light, light, 255]));
            let foot = melted(&cover);
            // The buttons end at 46 of the 320 points a cover is high when the player opens.
            for y in (0..46).chain(150..300) {
                let pixel = foot.get_pixel(150, y).0;
                assert_eq!(pixel[3], 255, "at {y}");
                assert!(f32::from(pixel[1]) <= MELTED_LIGHT + 1., "{light} at {y}");
            }
        }
    }

    #[test]
    fn a_veil_lets_the_cover_through_and_then_covers_it() {
        let veil = Veil {
            from: 0.4,
            to: 0.8,
            most: 0.5,
        };
        assert_eq!(veil.at(0.), 0.);
        assert_eq!(veil.at(0.4), 0.);
        assert_eq!(veil.at(0.9), 0.5);
        assert!(veil.at(0.6) > 0. && veil.at(0.6) < 0.5);
    }
}

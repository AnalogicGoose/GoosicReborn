//! A cover with no frame. At the top of a page it loses its detail towards its edges and then
//! itself, into the artwork's colours behind it. In the full player it carries on past its edges
//! instead (`extended`). GPUI cannot mask a picture, so the edges are drawn into a copy of it, once
//! for each song and away from the window's thread. The colours are the same cover's, moving
//! (`artwork_field`), and at the cover's edge they are its own.

mod extended;

use std::sync::Arc;
use std::time::{Duration, Instant};

use goosic_gpui_kit::{motion::blend, Motion, Radius, Theme};
use goosic_shell_support::artwork_field::{compose, shade, sizes, Reads, Scene, Texture};
use gpui::{
    div, img, prelude::*, relative, AnyElement, Context, Hsla, ImgResourceLoader, ObjectFit,
    Pixels, RenderImage, Resource, Task, Window,
};

use crate::artwork::{is_fetchable, sized_artwork_url};
use crate::artwork_attempt::{Attempt, Request, Scope};
use crate::hero::page_tint;

/// Request and retain at most this many pixels along the longest edge. The full player's cover is
/// larger than any other and always sharp.
const LONGEST_ON_STAGE: u32 = 1200;
const LONGEST: u32 = 1080;
/// The same for a cover on a page, which is much smaller than the player's.
const LONGEST_ON_PAGE: u32 = 720;
/// The same for a banner, which is as wide as the window. YouTube Music serves them at this size.
const LONGEST_BANNER: u32 = 2880;
/// How many pixels across the moving colours are made. They hold no detail.
const FIELD: usize = 112;
/// How many times as many while the full player's cover gives way to the next. What is behind the
/// edges of the two then changes within less than one of those pixels.
const FINER: usize = 2;
/// How many a sheet's are enlarged to. GPUI clips to rectangles alone, so the corners of a sheet's
/// colours are the picture's own, and nothing of it can lie outside them.
const SHEET_FIELD: u32 = 504;
/// How many times larger a page's still colours are made than they are worked out. See [`smoothed`].
const SMOOTHER: u32 = 4;
/// How often they are made again: they are soft and slow, and more could not be seen.
pub const FIELD_FRAME: Duration = Duration::from_millis(33);

/// What becomes of a picture's edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cut {
    /// None can be seen: the full player's cover goes out of focus towards all four, and its
    /// colours flow on past them.
    #[default]
    Edges,
    /// The same for a cover on a page, which is smaller and stays where the page has it.
    Page,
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

/// What becomes of the colours once they are made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Finish {
    Plain,
    /// They let what is under them through.
    Veiled(Veil),
    /// They are as dark as with [`Bleed::shade`] over them, in one picture.
    Shaded(Reads),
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
    finish: Finish,
}

#[derive(Default)]
pub struct Bleed {
    url: Option<String>,
    cut: Cut,
    now: Option<Pictures>,
    /// The last song's, until the next has come in over it.
    before: Option<Pictures>,
    changed: Option<Instant>,
    /// How far through the change it is, and when that was last seen to.
    passed: Duration,
    seen: Option<Instant>,
    part: f32,
    aspect: f64,
    baking: Option<Task<()>>,
    /// `now` is still the last song's, since a cover on its way in finishes coming first. The next
    /// one waits here for that.
    owed: bool,
    next: Option<(Pictures, f64)>,
    /// Outcome and identity of the current presentation attempt.
    attempt: Attempt,
    /// The colours as last made, and when. A page that fades between two keeps both.
    fields: [Option<Field>; 2],
    /// What lies over the full player's colours and its cover.
    shade: Option<Field>,
}

/// What stands on a cover or its colours is always white on dark. Everything else is as it was.
pub fn over_colours(outer: &Theme) -> Theme {
    let mut theme = outer.with_appearance(true);
    // Over a picture grey is lost; white that lets a little of it through is not.
    theme.colors.text_secondary = gpui::white().opacity(0.74);
    theme.colors.text_tertiary = gpui::white().opacity(0.55);
    theme
}

/// `field`, larger, with each channel rounded up or down by chance. A light that fades across a whole
/// window changes by less than one step of a channel from pixel to pixel. Stretched as it is, all three
/// channels take that step along the same line, and the light is seen to be in stripes.
pub fn smoothed(field: &image::RgbaImage) -> image::RgbaImage {
    let (columns, rows) = (field.width() as usize, field.height() as usize);
    // Between which two of the field's pixels each one is, and how far.
    let along = |many: usize| -> Vec<(usize, usize, f32)> {
        (0..many * SMOOTHER as usize)
            .map(|at| {
                let at = ((at as f32 + 0.5) / SMOOTHER as f32 - 0.5).clamp(0., many as f32 - 1.);
                (at as usize, (at as usize + 1).min(many - 1), at.fract())
            })
            .collect()
    };
    let (across, down) = (along(columns), along(rows));
    let raw = field.as_raw();
    let mut out = Vec::with_capacity(across.len() * down.len() * 4);
    let mut chance = 0x9e37_79b9_u32;
    for &(top, bottom, lower) in &down {
        for &(left, right, further) in &across {
            for channel in 0..3 {
                let of = |x: usize, y: usize| f32::from(raw[(y * columns + x) * 4 + channel]);
                let upper = of(left, top) + (of(right, top) - of(left, top)) * further;
                let under = of(left, bottom) + (of(right, bottom) - of(left, bottom)) * further;
                chance ^= chance << 13;
                chance ^= chance >> 17;
                chance ^= chance << 5;
                let up = (chance >> 8) as f32 / (1 << 24) as f32;
                out.push((upper + (under - upper) * lower + up) as u8);
            }
            out.push(255);
        }
    }
    image::RgbaImage::from_raw(across.len() as u32, down.len() as u32, out)
        .expect("as many pixels as were made")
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

    /// Whether its colours are a picture. A black border goes on as black on a page, where nothing
    /// has to be drawn. In the full player it goes on as the black it is, which is rarely 0, or the
    /// cover would have an edge there.
    fn has_field(&self) -> bool {
        self.has_motion() || (self.endless() && self.has_colours())
    }

    /// Whether the cover has no edge that could be seen.
    fn endless(&self) -> bool {
        matches!(self.cut, Cut::Edges | Cut::Page)
    }

    /// Whether one cover is giving way to another.
    pub fn turns(&self) -> bool {
        !self.attempt.failed() && self.before.is_some() && (self.now.is_some() || self.owed)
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
        release(self.next.take().map(|(pictures, _)| pictures), window, cx);
        self.owed = false;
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
            Cut::Edges => sized_artwork_url(url, LONGEST_ON_STAGE),
            Cut::Circle => sized_artwork_url(url, LONGEST),
            Cut::Page | Cut::Melt => sized_artwork_url(url, LONGEST_ON_PAGE),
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
            let wants = self.next.is_none() && (self.now.is_none() || self.owed);
            if let (Some(url), true, None) = (self.url.clone(), wants, &self.baking) {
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
            self.baking = None;
            release(self.next.take().map(|(pictures, _)| pictures), window, cx);
            // Songs skipped quickly: the cover on its way in still arrives, or it would jump.
            self.owed = wanted.is_some() && self.endless() && self.now.is_some();
            if !self.owed {
                let old = self.now.take();
                if let Some(old) = old {
                    release(self.before.replace(old), window, cx);
                }
                self.changes(wanted.is_none());
            }
            self.url = wanted;
        }
    }

    fn changes(&mut self, begins: bool) {
        self.changed = begins.then(Instant::now);
        (self.passed, self.seen) = (Duration::ZERO, None);
    }

    /// The next cover takes its turn, once the last has come in.
    fn take_next(&mut self) {
        if self.changed.is_some() {
            return;
        }
        if let Some((pictures, aspect)) = self.next.take() {
            self.owed = false;
            self.before = self.now.replace(pictures);
            self.aspect = aspect;
            self.changes(true);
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
                    if bleed.owed {
                        bleed.next = Some((pictures, aspect));
                        bleed.take_next();
                    } else {
                        bleed.now = Some(pictures);
                        bleed.aspect = aspect;
                        bleed.changes(true);
                    }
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
            // One that another already waits for hurries.
            const HURRIES: f32 = 2.5;
            let now = Instant::now();
            let since = now.saturating_duration_since(self.seen.replace(now).unwrap_or(changed));
            self.passed += since.mul_f32(if self.owed { HURRIES } else { 1. });
            let motion = match self.cut {
                Cut::Edges => Motion::Song,
                _ => Motion::Backdrop,
            };
            match motion.progress(self.passed).filter(|_| !still) {
                Some(part) => {
                    self.part = part;
                    window.request_animation_frame();
                }
                None => {
                    self.changed = None;
                    release(self.before.take(), window, cx);
                    if self.next.is_some() {
                        self.take_next();
                        self.part = if still { 1. } else { 0. };
                        window.request_animation_frame();
                    }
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
        let held = self.fields.iter_mut().chain([&mut self.shade]);
        for field in held.filter_map(Option::take) {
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

    /// What makes the full player's cover and its colours together dark enough for the words on them,
    /// over all of their parent. It does not move with the colours.
    pub fn shade(
        &mut self,
        scene: Scene,
        reads: Reads,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<AnyElement> {
        let scene = Scene {
            seconds: 0.,
            ..scene
        };
        let (now, before) = (self.now.as_ref(), self.before.as_ref());
        let cover_id = now.or(before).map(|held| held.cover.id)?;
        let part = if now.is_some() && before.is_some() {
            self.part
        } else {
            1.
        };
        let finish = Finish::Shaded(reads);
        let same = |held: &Field| {
            (held.cover_id, held.scene, held.part, held.finish) == (cover_id, scene, part, finish)
        };
        if !self.shade.as_ref().is_some_and(same) {
            let rows = rows(scene);
            let pixels = shade(
                now.map(|held| &held.colors),
                before.map(|held| &held.colors),
                part,
                with_rim(scene, FIELD),
                reads,
                (FIELD, rows),
            );
            let picture = pixels
                .and_then(|pixels| image::RgbaImage::from_raw(FIELD as u32, rows as u32, pixels));
            let next = picture.map(|picture| Field {
                picture: Arc::new(RenderImage::new(vec![image::Frame::new(picture)])),
                made: Instant::now(),
                scene,
                part,
                cover_id,
                finish,
            });
            if let Some(old) = std::mem::replace(&mut self.shade, next) {
                cx.drop_image(old.picture, Some(window));
            }
        }
        self.over_all(self.shade.as_ref()?)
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
        self.make_as(at, scene, Finish::Plain, moving, window, cx);
    }

    /// The colours with what [`Self::shade`] would lay over them, for where the cover is not between.
    pub fn make_shaded(
        &mut self,
        at: usize,
        scene: Scene,
        reads: Reads,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.make_as(at, scene, Finish::Shaded(reads), false, window, cx);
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
        let finish = veil.map_or(Finish::Plain, Finish::Veiled);
        self.make_as(at, scene, finish, moving, window, cx);
    }

    fn make_as(
        &mut self,
        at: usize,
        scene: Scene,
        finish: Finish,
        moving: bool,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        if !self.has_field() {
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
            let same = held.scene == scene && held.part == part && held.finish == finish;
            let drifted = Scene {
                seconds: scene.seconds,
                ..held.scene
            };
            // A cover with no edge ends nowhere in its colours. They have to keep up with it while it
            // moves or gives way to the next, or it would end where they are behind.
            let keeps_up = self.endless() && (held.part != part || drifted != scene);
            if same || (!keeps_up && held.made.elapsed() < FIELD_FRAME) {
                if !same && !moving {
                    window.request_animation_frame();
                }
                return;
            }
        }
        let edges = self.endless() && scene.words_x.is_some();
        // A page's cover is small beside its window, and its colours are made only once.
        let finer = if edges && part < 1. { FINER } else { 1 };
        let seen = if edges {
            with_rim(scene, FIELD * finer)
        } else {
            scene
        };
        let (columns, rows) = (FIELD * finer, rows(scene) * finer);
        let mut pixels = compose(
            now.map(|held| &held.colors),
            before.map(|held| &held.colors),
            part,
            seen,
            (columns, rows),
        );
        if let Finish::Shaded(reads) = finish {
            let shades = shade(
                now.map(|held| &held.colors),
                before.map(|held| &held.colors),
                part,
                seen,
                reads,
                (columns, rows),
            );
            let shades = shades.unwrap_or_default();
            for (pixel, shade) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(shades.as_chunks::<4>().0)
            {
                let light = 1. - f32::from(shade[3]) / 255.;
                for channel in &mut pixel[..3] {
                    *channel = (f32::from(*channel) * light).round() as u8;
                }
            }
        }
        if let Finish::Veiled(veil) = finish {
            for (row, pixels) in pixels.chunks_exact_mut(columns * 4).enumerate() {
                let covers = veil.at((row as f32 + 0.5) / rows as f32);
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    pixel[3] = (f32::from(pixel[3]) * covers).round() as u8;
                }
            }
        }
        let Some(mut picture) = image::RgbaImage::from_raw(columns as u32, rows as u32, pixels)
        else {
            return;
        };
        if scene.plain {
            picture = smoothed(&picture);
        }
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
            finish,
        };
        if let Some(old) = self.fields[at].replace(field) {
            cx.drop_image(old.picture, Some(window));
        }
    }

    /// The colours [`Self::make_veiled`] last made, over all of a parent whose corners are `corner`
    /// round. GPUI clips to rectangles alone, so there the corners are the picture's own.
    pub fn veiled(&self, at: usize, corner: Pixels) -> Option<AnyElement> {
        if corner <= gpui::px(0.) || !self.has_field() {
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
        let shown = self.shown()?;
        if !self.has_field() {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::black())
                    .opacity(shown)
                    .into_any_element(),
            );
        }
        let field = self.fields[at].as_ref()?;
        let picture = &field.picture;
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
        self.over_all(field)
    }

    /// How much is seen of the colours, or nothing when there are none.
    fn shown(&self) -> Option<f32> {
        if self.attempt.failed() {
            return None;
        }
        Some(match (&self.now, &self.before) {
            (None, None) => return None,
            (Some(_), None) => self.part,
            (None, Some(_)) if self.url.is_none() => 1. - self.part,
            _ => 1.,
        })
    }

    fn over_all(&self, field: &Field) -> Option<AnyElement> {
        let shown = self.shown()?;
        // Its outermost pixels would be blended with their neighbours in memory, so they lie
        // outside the window.
        let past = 1. / field.picture.size(0).width.0 as f32;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .opacity(shown)
                .child(
                    img(field.picture.clone())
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
        // As their colours are drawn, or an edge would show between the two.
        let (next, last) = match (&self.now, &self.before) {
            (Some(_), Some(_)) if self.endless() => sizes(self.part),
            _ => (1., 1.),
        };
        let draw = |pictures: &Pictures, size: f64| {
            let sized = size as f32;
            let around = pictures.around;
            let size = pictures.cover.size(0);
            let (wide, tall) = (size.width.0 as f32, size.height.0 as f32);
            let own_wide = (wide - (around.sides * 2) as f32).max(1.);
            let own_tall = (tall - (around.top + around.foot) as f32).max(1.);
            let scale = (width / own_wide).min(height / own_tall) * sized;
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
        // The full player's colours make up for what this lets through of them.
        let leaving = if self.now.is_some() || self.url.is_none() {
            1. - self.part
        } else {
            1.
        };
        div()
            .relative()
            .w(width)
            .h(height)
            .children(
                self.before
                    .as_ref()
                    .map(|old| draw(old, last).opacity(leaving)),
            )
            .children(
                self.now
                    .as_ref()
                    .map(|new| draw(new, next).opacity(self.part)),
            )
            .into_any_element()
    }
}

/// The same scene with what lies past the window's edges when a picture of it, `columns` across, is
/// drawn with its outermost pixels there. Without it the colours would lie further out than the cover
/// they belong to, by as much as their own pixels are wide.
fn with_rim(scene: Scene, columns: usize) -> Scene {
    let past = 1. / columns as f64;
    let (across, down) = (scene.width * past, scene.height * past);
    Scene {
        width: scene.width + 2. * across,
        height: scene.height + 2. * down,
        cover: goosic_shell_support::immersive::Cover {
            x: scene.cover.x + across,
            y: scene.cover.y + down,
            ..scene.cover
        },
        words_x: scene.words_x.map(|x| x + across),
        controls_y: scene.controls_y + down,
        ..scene
    }
}

/// How many rows of colours are made for a window.
fn rows(scene: Scene) -> usize {
    let rows = (FIELD as f64 * scene.height / scene.width.max(1.)).round();
    (rows as usize).clamp(16, FIELD * 2)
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
    } else if cut == Cut::Page {
        let [r, g, b] = colors.page();
        Some(gpui::Rgba { r, g, b, a: 1. }.into())
    } else {
        page_tint(pixels, width, height)
    };
    let (wide, tall) = (width as u32, height as u32);
    let mut around = Around::default();
    let picture = match cut {
        Cut::Page => extended::faded(bounded(pixels, wide, tall, LONGEST_ON_PAGE)?),
        Cut::Edges => {
            let picture = bounded(pixels, wide, tall, LONGEST_ON_STAGE)?;
            let (picture, beyond) = extended::extended(&picture);
            around = beyond;
            picture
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
const MELTED_LIGHT: f32 = 112.;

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
    in_rows(&mut out, draw);
    out
}

/// Draws a picture's rows on several threads: a cover with what is around it is millions of pixels,
/// and the page waits for it. The rows are dealt out one by one, since some are only copied.
fn in_rows(picture: &mut image::RgbaImage, draw: impl Fn(u32, &mut [u8]) + Sync) {
    let across = picture.width() as usize * 4;
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get().min(8));
    let mut dealt: Vec<Vec<(u32, &mut [u8])>> = (0..workers).map(|_| Vec::new()).collect();
    for (at, row) in picture.chunks_exact_mut(across).enumerate() {
        dealt[at % workers].push((at as u32, row));
    }
    let draw = &draw;
    std::thread::scope(|scope| {
        for rows in dealt {
            scope.spawn(move || rows.into_iter().for_each(|(at, row)| draw(at, row)));
        }
    });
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

    #[test]
    fn the_colours_lie_where_the_cover_does_however_finely_they_are_made() {
        let cover = goosic_shell_support::immersive::Cover {
            x: 100.,
            y: 60.,
            width: 440.,
            height: 440.,
        };
        let scene = Scene {
            width: 1280.,
            height: 800.,
            cover,
            continues: 440.,
            words_x: Some(660.),
            controls_y: 520.,
            plain: false,
            strength: 1.,
            seconds: 0.,
        };
        for columns in [FIELD, FIELD * FINER] {
            let whole = with_rim(scene, columns);
            // As `over_all` draws it: larger than the window, and as far past each edge.
            let past = 1. / columns as f64;
            let drawn =
                |at: f64, of: f64, window: f64| (at / of * (1. + 2. * past) - past) * window;
            for (at, wanted) in [
                (whole.cover.x, 100.),
                (whole.cover.x + whole.cover.width, 540.),
                (whole.words_x.unwrap(), 660.),
            ] {
                assert!((drawn(at, whole.width, 1280.) - wanted).abs() < 1e-6);
            }
            for (at, wanted) in [(whole.cover.y, 60.), (whole.controls_y, 520.)] {
                assert!((drawn(at, whole.height, 800.) - wanted).abs() < 1e-6);
            }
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
                cut: Cut::Page,
                now: bake(&cover, Cut::Page).map(|(pictures, _)| pictures),
                ..Default::default()
            },
            wanted: (Some(COVER), Cut::Page),
        });
        page.read_with(cx, |page, _| assert!(page.art.now.is_some()));
        // The artist is asked for, and the cover starts to leave.
        page.update(cx, |page, cx| {
            page.wanted = (None, Cut::Page);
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
                url: sized_artwork_url(OLD, LONGEST_ON_STAGE),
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

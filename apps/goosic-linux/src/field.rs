//! The full player's and Mini Player's backdrop: the playing cover's own colours, as Music draws
//! them. A small, twisted, blurred and graded copy of the cover fills the window over black, and
//! a second, larger copy at 64 percent sways slowly about an off-centre pivot above it. The rear
//! copy is turned upside down so the two contribute different colour regions. This follows the
//! macOS `NowPlayingArtworkTexture` recipe step for step.

use crate::artwork::ArtworkCache;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

/// Side of the square texture, in pixels. The blur makes anything larger wasted work.
pub const SIDE: usize = 128;
/// Radius of each of the two box passes, which together make the 37-pixel tent macOS uses.
const BOX_RADIUS: usize = 9;
/// The farthest the front copy turns either way, in radians.
const TURN: f64 = 0.29;
/// One full sway, there and back on both sides, in seconds.
const SWAY_SECONDS: f64 = 22.0;
/// Opacity of the front copy over the rear one.
const OVERLAY_OPACITY: f32 = 0.64;
/// Redraws are held to about 30 a second: the sway is slow and the glass resamples each one.
const FRAME_SECONDS: f64 = 1.0 / 30.0;

/// Lifts midtones and bounds the brightest values behind white text, at about four fifths of
/// full brightness, as Music's full-screen field runs.
fn tone(value: u8) -> u8 {
    static CURVE: OnceLock<[u8; 256]> = OnceLock::new();
    CURVE.get_or_init(|| {
        let mut curve = [0u8; 256];
        for (index, slot) in curve.iter_mut().enumerate() {
            *slot = ((index as f64 / 255.0).powf(0.85) * 204.0).round() as u8;
        }
        curve
    })[usize::from(value)]
}

/// Strong saturation, then the tone curve: the blur and the blend of two turned copies both pull
/// colours toward each other, and without it the field greys out.
fn graded(channel: f32, luma: f32) -> u8 {
    let saturated = (luma + (channel - luma) * 1.9).round().clamp(0.0, 255.0) as u8;
    tone(saturated)
}

/// Where each output pixel reads from, for a twist that is strongest at the centre.
fn twist_map() -> &'static [u16] {
    static MAP: OnceLock<Vec<u16>> = OnceLock::new();
    MAP.get_or_init(|| {
        let side = SIDE as f64;
        let centre = (side - 1.0) / 2.0;
        (0..SIDE * SIDE)
            .map(|index| {
                let x = (index % SIDE) as f64 - centre;
                let y = (index / SIDE) as f64 - centre;
                let weight = (1.0 - x.hypot(y) / (side * 0.66)).max(0.0);
                let angle = 2.9 * weight * weight;
                let (sine, cosine) = angle.sin_cos();
                let column = (centre + x * cosine - y * sine)
                    .round()
                    .clamp(0.0, side - 1.0);
                let row = (centre + x * sine + y * cosine)
                    .round()
                    .clamp(0.0, side - 1.0);
                (row as usize * SIDE + column as usize) as u16
            })
            .collect()
    })
}

/// One box pass along rows (`horizontal`) or columns, with the edges extended.
fn box_pass(input: &[u8], output: &mut [u8], horizontal: bool) {
    let window = (2 * BOX_RADIUS + 1) as u32;
    for line in 0..SIDE {
        let at = |step: usize| {
            let (x, y) = if horizontal {
                (step, line)
            } else {
                (line, step)
            };
            (y * SIDE + x) * 4
        };
        for channel in 0..3 {
            let sample = |step: isize| {
                u32::from(input[at(step.clamp(0, SIDE as isize - 1) as usize) + channel])
            };
            let mut sum: u32 = (-(BOX_RADIUS as isize)..=BOX_RADIUS as isize)
                .map(sample)
                .sum();
            for step in 0..SIDE {
                output[at(step) + channel] = ((sum + window / 2) / window) as u8;
                let step = step as isize;
                sum = sum + sample(step + BOX_RADIUS as isize + 1)
                    - sample(step - BOX_RADIUS as isize);
            }
        }
        for step in 0..SIDE {
            output[at(step) + 3] = 255;
        }
    }
}

/// The backdrop texture for a cover given as straight RGBA rows: the cover filled into a square
/// over black, twisted, blurred with a wide tent and graded. Returns `SIDE * SIDE` RGBA pixels.
pub fn texture(rgba: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return None;
    }
    // Fill the square, cropping the longer side evenly, as the macOS shell draws it.
    let short = width.min(height) as f64;
    let left = (width as f64 - short) / 2.0;
    let top = (height as f64 - short) / 2.0;
    let mut square = vec![0u8; SIDE * SIDE * 4];
    for row in 0..SIDE {
        let y = (top + (row as f64 + 0.5) * short / SIDE as f64) as usize;
        for column in 0..SIDE {
            let x = (left + (column as f64 + 0.5) * short / SIDE as f64) as usize;
            let from = (y.min(height - 1) * width + x.min(width - 1)) * 4;
            let to = (row * SIDE + column) * 4;
            square[to..to + 3].copy_from_slice(&rgba[from..from + 3]);
            square[to + 3] = 255;
        }
    }
    let mut warped = vec![0u8; SIDE * SIDE * 4];
    for (index, &from) in twist_map().iter().enumerate() {
        let from = usize::from(from) * 4;
        warped[index * 4..index * 4 + 4].copy_from_slice(&square[from..from + 4]);
    }
    // Two box passes each way make the tent.
    let mut scratch = vec![0u8; SIDE * SIDE * 4];
    for horizontal in [true, false, true, false] {
        box_pass(&warped, &mut scratch, horizontal);
        std::mem::swap(&mut warped, &mut scratch);
    }
    for pixel in warped.as_chunks_mut::<4>().0 {
        let [red, green, blue] = [pixel[0], pixel[1], pixel[2]].map(f32::from);
        let luma = red * 0.2126 + green * 0.7152 + blue * 0.0722;
        pixel[0] = graded(red, luma);
        pixel[1] = graded(green, luma);
        pixel[2] = graded(blue, luma);
    }
    Some(warped)
}

/// The front copy's turn at `time` seconds: out to one side, back, out to the other and back,
/// easing in and out of each leg.
pub fn sway(time: f64) -> f64 {
    let leg = SWAY_SECONDS / 4.0;
    let phase = time.rem_euclid(SWAY_SECONDS);
    let index = (phase / leg).floor() as usize % 4;
    let progress = (phase - index as f64 * leg) / leg;
    let eased = progress * progress * (3.0 - 2.0 * progress);
    let [from, to] = [[0.0, TURN], [TURN, 0.0], [0.0, -TURN], [-TURN, 0.0]][index];
    from + (to - from) * eased
}

/// How much larger than the window the front copy is, so its edges stay outside the window
/// through the whole sway about the off-centre pivot.
pub fn overlay_scale(width: f64, height: f64) -> f64 {
    let (pivot_x, pivot_y) = pivot(width, height);
    let excursion = 2.0 * pivot_x.hypot(pivot_y) * (TURN / 2.0).sin();
    let cross = TURN.sin();
    1.46_f64
        .max(1.0 + (height * cross + 2.0 * excursion) / width)
        .max(1.0 + (width * cross + 2.0 * excursion) / height)
}

/// The pivot, measured from the window's centre.
fn pivot(width: f64, height: f64) -> (f64, f64) {
    (-0.22 * width, 0.19 * height)
}

/// A square texture laid over `bounds` so it fills them, cropping evenly.
fn fill(snapshot: &gtk::Snapshot, texture: &gdk::Texture, bounds: &graphene::Rect) {
    let side = bounds.width().max(bounds.height());
    let square = graphene::Rect::new(
        bounds.x() + (bounds.width() - side) / 2.0,
        bounds.y() + (bounds.height() - side) / 2.0,
        side,
        side,
    );
    snapshot.push_clip(bounds);
    snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Linear, &square);
    snapshot.pop();
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct FieldWidget {
        pub texture: RefCell<Option<gdk::Texture>>,
        pub reduce_motion: Cell<bool>,
        pub high_contrast: Cell<bool>,
        pub angle: Cell<f64>,
        pub started: Cell<Option<Instant>>,
        pub drawn_at: Cell<f64>,
        pub tick: RefCell<Option<gtk::TickCallbackId>>,
        pub on_tick: RefCell<Option<Rc<dyn Fn()>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FieldWidget {
        const NAME: &'static str = "GoosicArtworkField";
        type Type = super::FieldWidget;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for FieldWidget {
        fn dispose(&self) {
            if let Some(id) = self.tick.borrow_mut().take() {
                id.remove();
            }
        }
    }

    impl WidgetImpl for FieldWidget {
        fn map(&self) {
            self.parent_map();
            self.obj().sync_motion();
        }

        fn unmap(&self) {
            if let Some(id) = self.tick.borrow_mut().take() {
                id.remove();
            }
            self.parent_unmap();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let width = f64::from(obj.width());
            let height = f64::from(obj.height());
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            snapshot.append_color(&gdk::RGBA::BLACK, &bounds);
            if self.high_contrast.get() {
                return;
            }
            let texture = self.texture.borrow();
            let Some(texture) = texture.as_ref() else {
                return;
            };
            snapshot.push_clip(&bounds);

            // The rear copy, upside down.
            snapshot.save();
            snapshot.translate(&graphene::Point::new(width as f32, height as f32));
            snapshot.scale(-1.0, -1.0);
            fill(snapshot, texture, &bounds);
            snapshot.restore();

            // The front copy, larger, turned about the pivot.
            let scale = overlay_scale(width, height);
            let (outer_width, outer_height) = (width * scale, height * scale);
            let (pivot_x, pivot_y) = pivot(width, height);
            snapshot.save();
            snapshot.translate(&graphene::Point::new(
                (width / 2.0 + pivot_x) as f32,
                (height / 2.0 + pivot_y) as f32,
            ));
            snapshot.rotate(self.angle.get().to_degrees() as f32);
            let outer = graphene::Rect::new(
                (-(outer_width / 2.0 + pivot_x)) as f32,
                (-(outer_height / 2.0 + pivot_y)) as f32,
                outer_width as f32,
                outer_height as f32,
            );
            snapshot.push_opacity(f64::from(OVERLAY_OPACITY));
            fill(snapshot, texture, &outer);
            snapshot.pop();
            snapshot.restore();

            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct FieldWidget(ObjectSubclass<imp::FieldWidget>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FieldWidget {
    fn default() -> Self {
        let widget: Self = glib::Object::new();
        widget.set_can_target(false);
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        widget
    }
}

impl FieldWidget {
    pub fn set_on_tick(&self, callback: Rc<dyn Fn()>) {
        *self.imp().on_tick.borrow_mut() = Some(callback);
    }

    fn set_texture(&self, texture: Option<gdk::Texture>) {
        *self.imp().texture.borrow_mut() = texture;
        self.sync_motion();
        self.queue_draw();
        self.notify_glass();
    }

    fn set_options(&self, reduce_motion: bool, high_contrast: bool) {
        let imp = self.imp();
        let changed = imp.reduce_motion.replace(reduce_motion)
            != reduce_motion | (imp.high_contrast.replace(high_contrast) != high_contrast);
        if changed {
            if reduce_motion {
                imp.angle.set(0.0);
            }
            self.sync_motion();
            self.queue_draw();
            self.notify_glass();
        }
    }

    fn notify_glass(&self) {
        if let Some(callback) = self.imp().on_tick.borrow().as_ref() {
            callback();
        }
    }

    /// Runs the sway on the frame clock, so it stops by itself whenever the window isn't being
    /// drawn (hidden or minimised), and not at all under reduced motion or on a renderer without
    /// a GPU, where every frame of it would be drawn on the main thread.
    fn sync_motion(&self) {
        let imp = self.imp();
        let run = self.is_mapped()
            && crate::glass::blur_enabled()
            && !imp.reduce_motion.get()
            && !imp.high_contrast.get()
            && imp.texture.borrow().is_some();
        if !run {
            if let Some(id) = imp.tick.borrow_mut().take() {
                id.remove();
            }
            return;
        }
        if imp.tick.borrow().is_some() {
            return;
        }
        let id = self.add_tick_callback(|widget, _clock| {
            let imp = widget.imp();
            let started = imp.started.get().unwrap_or_else(Instant::now);
            imp.started.set(Some(started));
            let now = started.elapsed().as_secs_f64();
            if now - imp.drawn_at.get() >= FRAME_SECONDS {
                imp.drawn_at.set(now);
                imp.angle.set(sway(now));
                widget.queue_draw();
                widget.notify_glass();
            }
            glib::ControlFlow::Continue
        });
        *imp.tick.borrow_mut() = Some(id);
    }
}

/// Loads the playing cover for a `FieldWidget` and builds its texture.
pub struct ArtworkField {
    pub widget: FieldWidget,
    cache: Rc<ArtworkCache>,
    shown: RefCell<Option<String>>,
    pending: RefCell<Option<gtk::Image>>,
}

impl ArtworkField {
    pub fn new(cache: Rc<ArtworkCache>) -> Self {
        Self {
            widget: FieldWidget::default(),
            cache,
            shown: RefCell::new(None),
            pending: RefCell::new(None),
        }
    }

    pub fn set_options(&self, reduce_motion: bool, high_contrast: bool) {
        self.widget.set_options(reduce_motion, high_contrast);
    }

    pub fn update(&self, remote: Option<&str>) {
        if self.shown.borrow().as_deref() == remote {
            return;
        }
        *self.shown.borrow_mut() = remote.map(str::to_owned);
        self.pending.borrow_mut().take();
        let Some(remote) = remote else {
            self.widget.set_texture(None);
            return;
        };
        let image = gtk::Image::new();
        let weak = self.widget.downgrade();
        image.connect_paintable_notify(move |image| {
            let Some(widget) = weak.upgrade() else {
                return;
            };
            let Some(cover) = image.paintable().and_downcast::<gdk::Texture>() else {
                return;
            };
            let Some((rgba, width, height)) = straight_rgba(&cover) else {
                return;
            };
            let Some(pixels) = texture(&rgba, width, height) else {
                return;
            };
            let bytes = glib::Bytes::from_owned(pixels);
            let built = gdk::MemoryTexture::new(
                SIDE as i32,
                SIDE as i32,
                gdk::MemoryFormat::R8g8b8a8,
                &bytes,
                SIDE * 4,
            );
            widget.set_texture(Some(built.upcast()));
        });
        self.cache.show(Some(remote), &image);
        *self.pending.borrow_mut() = Some(image);
    }
}

/// The cover as straight RGBA rows. Covers are opaque, so premultiplication changes nothing.
fn straight_rgba(texture: &gdk::Texture) -> Option<(Vec<u8>, usize, usize)> {
    let width = usize::try_from(texture.width()).ok()?;
    let height = usize::try_from(texture.height()).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in bytes.chunks(stride).take(height) {
        rgba.extend_from_slice(&row[..width * 4]);
    }
    Some((rgba, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: usize, height: usize, colour: [u8; 3]) -> Vec<u8> {
        (0..width * height)
            .flat_map(|_| [colour[0], colour[1], colour[2], 255])
            .collect()
    }

    #[test]
    fn a_flat_cover_gives_a_flat_field_graded_below_white() {
        let field = texture(&solid(40, 30, [255, 255, 255]), 40, 30).unwrap();
        assert_eq!(field.len(), SIDE * SIDE * 4);
        assert!(field
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [204, 204, 204, 255]));
        let grey = texture(&solid(16, 16, [128, 128, 128]), 16, 16).unwrap();
        // Saturation leaves grey alone; the curve lifts the midtone.
        assert!(grey
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[0] == pixel[2] && pixel[0] > 110));
    }

    #[test]
    fn colour_is_pushed_further_from_grey() {
        let field = texture(&solid(8, 8, [180, 90, 60]), 8, 8).unwrap();
        let [red, green, blue] = [field[0], field[1], field[2]];
        assert!(red > green && green >= blue);
        assert!(i32::from(red) - i32::from(blue) > (180 - 60) * 204 / 255);
    }

    #[test]
    fn the_blur_spreads_a_hard_edge_into_a_gradient() {
        // Left half black, right half white.
        let mut cover = solid(SIDE, SIDE, [0, 0, 0]);
        for row in 0..SIDE {
            for column in SIDE / 2..SIDE {
                cover[(row * SIDE + column) * 4..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let field = texture(&cover, SIDE, SIDE).unwrap();
        let row = SIDE - 1;
        let at = |column: usize| field[(row * SIDE + column) * 4];
        assert!(at(0) < 10 && at(SIDE - 1) > 190);
        // The edge becomes a ramp many pixels wide rather than a step.
        let ramp = (0..SIDE)
            .filter(|&column| (20..190).contains(&at(column)))
            .count();
        assert!(ramp >= 12, "ramp is {ramp} pixels");
        assert!(texture(&[], 0, 0).is_none());
    }

    #[test]
    fn the_sway_rests_at_the_ends_of_each_leg_and_stays_inside_the_turn() {
        assert!(sway(0.0).abs() < 1e-9);
        assert!((sway(5.5) - TURN).abs() < 1e-9);
        assert!(sway(11.0).abs() < 1e-9);
        assert!((sway(16.5) + TURN).abs() < 1e-9);
        assert!(sway(22.0).abs() < 1e-9);
        for step in 0..440 {
            assert!(sway(f64::from(step) * 0.05).abs() <= TURN + 1e-9);
        }
    }

    #[test]
    fn the_front_copy_always_covers_the_window() {
        for (width, height) in [(1180.0, 780.0), (320.0, 470.0), (2560.0, 1080.0)] {
            let scale = overlay_scale(width, height);
            assert!(scale >= 1.46);
            // The window's corners stay inside the turned copy at the far ends of the sway.
            let (pivot_x, pivot_y) = pivot(width, height);
            for angle in [TURN, -TURN] {
                let (sine, cosine) = f64::sin_cos(-angle);
                for (x, y) in [(0.0, 0.0), (width, 0.0), (0.0, height), (width, height)] {
                    let (dx, dy) = (x - width / 2.0 - pivot_x, y - height / 2.0 - pivot_y);
                    let local_x = dx * cosine - dy * sine + pivot_x;
                    let local_y = dx * sine + dy * cosine + pivot_y;
                    assert!(local_x.abs() <= width * scale / 2.0, "{width}x{height}");
                    assert!(local_y.abs() <= height * scale / 2.0, "{width}x{height}");
                }
            }
        }
    }
}

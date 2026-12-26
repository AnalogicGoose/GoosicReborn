//! The scene of the Christmas greeting: a night with lights out of focus, a frosted bough with
//! Goosic's bauble on it, and snow. The bough is a picture made for it
//! (`tools/christmas-artwork`); everything that moves is drawn here, where it depends on nothing
//! but a clock, so a window that was hidden or held still goes on from where it stopped.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

use goosic_gpui_kit::Theme;
use goosic_shell_support::christmas::{greeting_due, Day};
use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size, App,
    Bounds, Context, Pixels, Point, RenderImage, Size, Task, Window,
};
use image::RgbaImage;

use crate::preferences::Preferences;

/// Today by the listener's own calendar. `GOOSIC_TODAY=2026-12-25` sets it for development.
#[cfg(not(test))]
pub fn today() -> Option<Day> {
    let held = std::env::var("GOOSIC_TODAY").ok();
    let date = match held.and_then(|text| text.parse::<jiff::civil::Date>().ok()) {
        Some(date) => date,
        None => jiff::Zoned::now().date(),
    };
    Some(Day {
        year: date.year().into(),
        month: date.month().unsigned_abs(),
        day: date.day().unsigned_abs(),
    })
}

/// Whether it is time to wish the listener a merry Christmas. It is only once a year: asking
/// counts as having wished it.
pub fn wish(cx: &mut App) -> bool {
    let wished = Preferences::get(cx).greeted_christmas;
    let year = today().and_then(|today| greeting_due(today, wished));
    if year.is_some() {
        Preferences::change(cx, |kept| kept.greeted_christmas = year);
    }
    year.is_some()
}

/// Tests say what day it is, or the greeting would open in the others every December.
#[cfg(test)]
pub fn today() -> Option<Day> {
    pretend::TODAY.get()
}

#[cfg(test)]
pub mod pretend {
    use super::Day;
    use std::cell::Cell;

    thread_local! {
        pub static TODAY: Cell<Option<Day>> = const { Cell::new(None) };
    }
}

// ── Where things go ─────────────────────────────────────────────────────────────────────────

/// The picture's width for each point of its height.
const WIDE: f32 = 2400. / 1057.;
/// What the greeting's own words need below the bough.
const WORDS: Pixels = px(214.);
const WORDS_COMPACT: Pixels = px(190.);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub view: Size<Pixels>,
    /// The bough and its baubles, hung from the window's top edge.
    pub bough: Bounds<Pixels>,
    /// Smaller words, for a window with little room.
    pub compact: bool,
}

impl Layout {
    pub fn fit(view: Size<Pixels>) -> Self {
        let compact = view.width < px(720.) || view.height < px(660.);
        let words = if compact { WORDS_COMPACT } else { WORDS };
        let tall = (view.height * 0.62)
            .min(view.height - words)
            // The baubles to either side stay in a tall, narrow window.
            .min(view.width * 1.5 / WIDE)
            .max(px(1.));
        let wide = tall * WIDE;
        Self {
            view,
            bough: Bounds::new(point((view.width - wide) / 2., px(0.)), size(wide, tall)),
            compact,
        }
    }
}

/// A number between 0 and 1 that is always the same for the same two.
fn chance(of: usize, which: u32) -> f32 {
    let mut n = (of as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(which.wrapping_mul(0x85EB_CA77));
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    ((n ^ (n >> 15)) >> 8) as f32 / (1u32 << 24) as f32
}

fn between(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

/// How far away snow falls. What is further is smaller, slower and fainter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Depth {
    Far,
    Near,
    /// Past the lens, out of focus.
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Flake {
    centre: Point<Pixels>,
    radius: Pixels,
    strength: f32,
}

impl Depth {
    /// How many fall in a window of 1280 by 816.
    fn count(self) -> f32 {
        match self {
            Self::Far => 110.,
            Self::Near => 62.,
            Self::Close => 9.,
        }
    }

    fn flakes(self, view: Size<Pixels>) -> usize {
        let part = f32::from(view.width) * f32::from(view.height) / (1280. * 816.);
        (self.count() * part.clamp(0.4, 2.5)).round() as usize
    }

    /// Where a flake is `seconds` into the snowfall. It leaves at the foot and comes in again at
    /// the top, and both lie outside the window.
    fn flake(self, index: usize, seconds: f32, view: Size<Pixels>) -> Flake {
        let of = |which| chance(index, which + self as u32 * 16);
        let (radius, speed, strength) = match self {
            Self::Far => (
                between(0.7, 1.3, of(0)),
                between(16., 27., of(1)),
                between(0.3, 0.6, of(2)),
            ),
            Self::Near => (
                between(1.4, 2.6, of(0)),
                between(34., 54., of(1)),
                between(0.6, 0.95, of(2)),
            ),
            Self::Close => (
                between(10., 26., of(0)),
                between(70., 105., of(1)),
                between(0.25, 0.55, of(2)),
            ),
        };
        let (width, height) = (f32::from(view.width), f32::from(view.height));
        let past = radius + 24.;
        let fall = height + past * 2.;
        let y = (of(3) * fall + speed * seconds) % fall - past;
        let sway = (seconds * between(0.35, 0.8, of(4)) + of(5) * TAU).sin();
        // A breath of wind to one side, stronger for what is nearer.
        let across = width + past * 2.;
        let x = (of(6) * across + speed * 0.16 * seconds + sway * speed * 0.3).rem_euclid(across);
        Flake {
            centre: point(px(x - past), px(y)),
            radius: px(radius),
            strength,
        }
    }
}

/// How bright a light is, from 0 to 1: a slow swell of its own, never a blink.
fn twinkle(index: usize, seconds: f32) -> f32 {
    let of = |which: u32| chance(index, which + 64);
    let wave = |speed: f32, at: f32| (seconds * speed + at * TAU).sin();
    let swell = wave(between(0.5, 1.1, of(0)), of(1)) * 0.6 + wave(1.9, of(2)) * 0.4;
    0.5 + 0.5 * swell
}

/// The bulbs in the picture, as parts of its width and height. `render.rs` prints these.
const BULBS: &[(f32, f32)] = &include!("../assets/christmas/bulbs.in");

// ── The clock ───────────────────────────────────────────────────────────────────────────────

/// Runs only while the scene moves.
#[derive(Default)]
struct Clock {
    passed: Duration,
    last: Option<Instant>,
}

impl Clock {
    /// The time in the scene, a little on from the last frame if it is moving. A frame that came
    /// late moves the snow no further than one that did not, or it would jump.
    fn tick(&mut self, moving: bool, now: Instant) -> f32 {
        let last = std::mem::replace(&mut self.last, moving.then_some(now));
        if let Some(last) = last.filter(|_| moving) {
            self.passed += (now - last).min(Duration::from_millis(100));
        }
        self.passed.as_secs_f32()
    }
}

// ── The pictures ────────────────────────────────────────────────────────────────────────────

/// How many strengths each soft light is made in. A picture is painted at one strength for all
/// its element, and one element for each of a hundred lights would be laid out every frame.
const STEPS: usize = 24;

/// A round light in one colour, as a picture for each of its strengths.
fn light(edge: u32, colour: u32, falls: impl Fn(f32) -> f32) -> Arc<RenderImage> {
    let [_, red, green, blue] = colour.to_be_bytes();
    let frames: Vec<_> = (1..=STEPS)
        .map(|step| {
            let strength = step as f32 / STEPS as f32;
            image::Frame::new(RgbaImage::from_fn(edge, edge, |x, y| {
                let from = |at: u32| (at as f32 + 0.5) / edge as f32 * 2. - 1.;
                let away = from(x).hypot(from(y));
                let alpha = falls(away).clamp(0., 1.) * strength;
                image::Rgba([blue, green, red, (alpha * 255.).round() as u8])
            }))
        })
        .collect();
    Arc::new(RenderImage::new(frames))
}

/// Paints one of a picture's frames over `bounds`, all but its outermost pixels: those would be
/// blended with whatever lies beside the picture in memory, and leave a hairline along its edge.
fn paint_picture(
    window: &mut Window,
    picture: Arc<RenderImage>,
    frame: usize,
    bounds: Bounds<Pixels>,
) {
    let pixels = picture.size(frame);
    let pixel = |length: Pixels, of: i32| length / (of - 2).max(1) as f32;
    let past = point(
        pixel(bounds.size.width, pixels.width.0),
        pixel(bounds.size.height, pixels.height.0),
    );
    let whole = Bounds::from_corners(bounds.origin - past, bounds.bottom_right() + past);
    let painted = window.paint_image(bounds, whole, Default::default(), picture, frame, false);
    if let Err(error) = painted {
        log::warn!("a picture of the greeting was not drawn: {error}");
    }
}

fn paint_light(
    window: &mut Window,
    light: &Arc<RenderImage>,
    centre: Point<Pixels>,
    reach: Size<Pixels>,
    strength: f32,
) {
    let step = (strength.clamp(0., 1.) * STEPS as f32).round() as usize;
    if step == 0 {
        return;
    }
    let corner = point(centre.x - reach.width, centre.y - reach.height);
    let bounds = Bounds::new(corner, size(reach.width * 2., reach.height * 2.));
    paint_picture(window, light.clone(), step - 1, bounds);
}

struct Lights {
    /// Discs, as a lens draws a point of light it is not focused on.
    discs: [Arc<RenderImage>; 4],
    glow: Arc<RenderImage>,
    flake: Arc<RenderImage>,
    /// Night, behind the words.
    shade: Arc<RenderImage>,
}

impl Lights {
    fn make() -> Self {
        let disc = |colour| {
            light(112, colour, |away| {
                let edge = 1. - ((away - 0.86) / 0.12).clamp(0., 1.);
                // A lens gathers a little more light at the rim.
                edge * (0.66 + 0.34 * (away / 0.86).min(1.).powi(4))
            })
        };
        let soft = |power: i32| move |away: f32| (1. - away).max(0.).powi(power);
        Self {
            discs: [0xFF9A2E, 0xFFBE5C, 0x4F8DFF, 0xFF5A3C].map(disc),
            glow: light(96, 0xFFC676, soft(3)),
            flake: light(64, 0xE8F0FF, |away| {
                let near = (1. - away).max(0.);
                near * near * (3. - 2. * near)
            }),
            shade: light(96, 0x070B1E, |away| {
                let near = (1. - away).max(0.);
                near * near * (3. - 2. * near)
            }),
        }
    }

    fn all(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.discs
            .iter()
            .chain([&self.glow, &self.flake, &self.shade])
    }
}

/// The bough from its colours and its mask, which are apart because a JPEG has no transparency
/// and a PNG of this many needles would be ten times the size.
fn bough() -> Option<RgbaImage> {
    let colour = image::load_from_memory(include_bytes!("../assets/christmas/colour.jpg"));
    let mask = image::load_from_memory(include_bytes!("../assets/christmas/mask.jpg"));
    let (colour, mask) = (colour.ok()?.into_rgb8(), mask.ok()?.into_luma8());
    if colour.dimensions() != mask.dimensions() {
        return None;
    }
    let mut whole = RgbaImage::new(colour.width(), colour.height());
    let parts = colour.pixels().zip(mask.pixels());
    for (pixel, (colour, mask)) in whole.pixels_mut().zip(parts) {
        let [red, green, blue] = colour.0;
        // What JPEG leaves around nothing is not a haze.
        let alpha = if mask.0[0] < 6 { 0 } else { mask.0[0] };
        pixel.0 = [blue, green, red, alpha];
    }
    Some(whole)
}

/// The scene, for as long as the greeting is open.
#[derive(Default)]
pub struct Scene {
    clock: Clock,
    lights: Option<Arc<Lights>>,
    source: Option<Arc<RgbaImage>>,
    /// The bough at the size it is drawn, because needles made smaller by the renderer shimmer.
    drawn: Option<Arc<RenderImage>>,
    making: Option<(u32, Task<()>)>,
    failed: bool,
    arrived: bool,
}

/// How long a window has to stay one size before the bough is made for it.
const SETTLES: Duration = Duration::from_millis(160);

impl Scene {
    /// Whether the bough is there to be seen, or never will be.
    pub fn arrived(&self) -> bool {
        self.arrived
    }

    /// Asks for the pictures, and for the bough again once the window has another size.
    pub fn prepare<V: 'static>(
        &mut self,
        layout: Layout,
        of: fn(&mut V) -> Option<&mut Scene>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        self.lights.get_or_insert_with(|| Arc::new(Lights::make()));
        if self.failed {
            return;
        }
        let points = f32::from(layout.bough.size.width) * window.scale_factor();
        let wanted = (points.round() as u32).max(1);
        let making = self.making.as_ref().map(|(width, _)| *width);
        if making == Some(wanted) {
            return;
        }
        let source = self.source.clone();
        let first = self.drawn.is_none();
        let task = cx.spawn_in(window, async move |this, cx| {
            if !first {
                cx.background_executor().timer(SETTLES).await;
            }
            let made = cx.background_spawn(async move {
                let source = match source {
                    Some(source) => source,
                    None => Arc::new(bough()?),
                };
                // Never larger than it was made; the renderer enlarges it without a fault.
                let width = wanted.min(source.width());
                let height = (width as f32 / WIDE).round().max(1.) as u32;
                let filter = image::imageops::FilterType::Triangle;
                let picture = image::imageops::resize(&*source, width, height, filter);
                let picture = RenderImage::new(vec![image::Frame::new(picture)]);
                Some((source, Arc::new(picture)))
            });
            let made = made.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(scene) = of(view) else { return };
                scene.arrived = true;
                match made {
                    Some((source, picture)) => {
                        scene.source = Some(source);
                        if let Some(old) = scene.drawn.replace(picture) {
                            cx.drop_image(old, Some(window));
                        }
                    }
                    // The greeting is still one without its picture.
                    None => {
                        log::warn!("the greeting's picture could not be read");
                        scene.failed = true;
                    }
                }
                cx.notify();
            });
        });
        self.making = Some((wanted, task));
    }

    /// Everything but the words. `lowered` is how far the bough has come down into the window.
    pub fn draw(
        &mut self,
        layout: Layout,
        lowered: f32,
        theme: &Theme,
        window: &mut Window,
    ) -> gpui::Div {
        let moving = !theme.reduce_motion && !theme.performance && window.is_window_active();
        if moving {
            window.request_animation_frame();
        }
        // Begun a while ago, so the lights are not all at one point of their swell.
        let seconds = 40. + self.clock.tick(moving, Instant::now());
        let whole = || div().absolute().top_0().left_0().size_full();
        let lights = self.lights.clone();
        let picture = self.drawn.clone();
        let shade = if theme.increase_contrast { 1. } else { 0.45 };
        whole()
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(0x050A1C), 0.),
                linear_color_stop(rgb(0x1C3478), 1.),
            ))
            // The warmth of a house, low down.
            .child(whole().bg(linear_gradient(
                0.,
                linear_color_stop(rgb(0xC0562A).alpha(0.3), 0.),
                linear_color_stop(rgb(0xC0562A).alpha(0.), 0.42),
            )))
            .children(lights.map(|lights| {
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        paint(&lights, picture, layout, lowered, shade, seconds, window)
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full()
            }))
    }

    /// Lets the pictures go, which would otherwise stay in the window's memory.
    pub fn rest(&mut self, window: &mut Window, cx: &mut App) {
        for light in self.lights.take().iter().flat_map(|lights| lights.all()) {
            cx.drop_image(light.clone(), Some(window));
        }
        if let Some(picture) = self.drawn.take() {
            cx.drop_image(picture, Some(window));
        }
        self.making = None;
    }
}

fn paint(
    lights: &Lights,
    picture: Option<Arc<RenderImage>>,
    layout: Layout,
    lowered: f32,
    shade: f32,
    seconds: f32,
    window: &mut Window,
) {
    let view = layout.view;
    let (width, height) = (f32::from(view.width), f32::from(view.height));
    let square = |reach: f32| size(px(reach), px(reach));

    let foot = layout.bough.bottom();
    let middle = point(view.width / 2., (foot + view.height) / 2.);
    let reach_of_words = size(
        (view.width * 0.75).min(px(720.)),
        (view.height - foot).max(px(1.)),
    );

    // Nothing bright crosses the words: 0 at their middle, and 1 well clear of them.
    let clear = |at: Point<Pixels>| {
        let aside = (at.x - middle.x) / reach_of_words.width;
        let below = (at.y - middle.y) / reach_of_words.height;
        (aside.hypot(below) - 0.55).clamp(0., 0.45) / 0.45
    };

    // Lights far behind, more of them low down, as a village lies.
    let discs = (30. * (width / 1280.).clamp(0.55, 2.)).round() as usize;
    for index in 0..discs {
        let of = |which: u32| chance(index, which + 200);
        let low = 1. - of(1).powf(1.7);
        let centre = point(px(of(0) * width), px(height * between(0.2, 1.02, low)));
        let reach = between(13., 46., of(2) * of(2)) * (height / 816.).clamp(0.7, 1.5);
        let bright = between(0.5, 1., twinkle(index, seconds * 0.5));
        let strength = between(0.34, 0.66, of(3)) * bright * clear(centre);
        let disc = &lights.discs[[0, 0, 1, 1, 2, 3][index % 6]];
        paint_light(window, disc, centre, square(reach), strength);
    }

    let snow = |depth: Depth, window: &mut Window| {
        for index in 0..depth.flakes(view) {
            let mut flake = depth.flake(index, seconds, view);
            if depth != Depth::Far {
                flake.strength *= between(0.12, 1., clear(flake.centre));
            }
            if depth == Depth::Close {
                let reach = size(flake.radius, flake.radius);
                paint_light(window, &lights.flake, flake.centre, reach, flake.strength);
                continue;
            }
            let corner = point(flake.centre.x - flake.radius, flake.centre.y - flake.radius);
            let bounds = Bounds::new(corner, size(flake.radius * 2., flake.radius * 2.));
            let white = gpui::white().opacity(flake.strength);
            window.paint_quad(fill(bounds, white).corner_radii(flake.radius));
        }
    };
    snow(Depth::Far, window);

    let mut bough = layout.bough;
    bough.origin.y -= bough.size.height * (1. - lowered);
    if let Some(picture) = picture {
        paint_picture(window, picture, 0, bough);
        for (index, (x, y)) in BULBS.iter().enumerate() {
            let centre = bough.origin + point(bough.size.width * *x, bough.size.height * *y);
            let bright = twinkle(index, seconds);
            let reach = f32::from(bough.size.height) * between(0.075, 0.1, bright);
            let strength = between(0.12, 0.85, bright);
            paint_light(window, &lights.glow, centre, square(reach), strength);
        }
    }

    // The words have to be read over whatever light is behind them.
    paint_light(window, &lights.shade, middle, reach_of_words, shade);

    snow(Depth::Near, window);
    snow(Depth::Close, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWS: [(f32, f32); 6] = [
        (552., 560.),
        (640., 1400.),
        (1280., 816.),
        (1100., 560.),
        (2560., 1080.),
        (3440., 1440.),
    ];

    #[test]
    fn the_words_have_room_below_the_baubles_in_any_window() {
        for (width, height) in VIEWS {
            let layout = Layout::fit(size(px(width), px(height)));
            let words = if layout.compact { WORDS_COMPACT } else { WORDS };
            let left = layout.view.height - layout.bough.bottom();
            assert!(left >= words, "{width} by {height} leaves {left:?}");
            // The three baubles lie between these parts of the picture.
            let at = |part: f32| layout.bough.left() + layout.bough.size.width * part;
            assert!(at(0.23) >= px(0.), "{width} by {height}");
            assert!(at(0.77) <= layout.view.width, "{width} by {height}");
        }
    }

    #[test]
    fn snow_falls_through_the_whole_window_and_comes_back() {
        let view = size(px(1280.), px(816.));
        for depth in [Depth::Far, Depth::Near, Depth::Close] {
            for index in 0..depth.flakes(view) {
                let start = depth.flake(index, 0., view);
                for step in 0..400 {
                    let flake = depth.flake(index, step as f32 * 0.25, view);
                    let past = flake.radius + px(24.);
                    assert_eq!(flake.radius, start.radius);
                    assert!(flake.centre.y >= -past && flake.centre.y <= view.height + past);
                    assert!(flake.centre.x >= -past && flake.centre.x <= view.width + past);
                }
                let soon = depth.flake(index, 0.02, view).centre.y;
                assert!(soon > start.centre.y || start.centre.y > view.height);
            }
        }
    }

    #[test]
    fn a_light_swells_and_never_goes_past_its_range() {
        for index in 0..60 {
            let seen: Vec<_> = (0..200).map(|i| twinkle(index, i as f32 * 0.1)).collect();
            assert!(seen.iter().all(|bright| (0. ..=1.).contains(bright)));
            let steps = seen.windows(2).map(|pair| (pair[1] - pair[0]).abs());
            assert!(steps.fold(0., f32::max) < 0.12, "light {index} blinks");
        }
    }

    #[test]
    fn the_clock_stands_while_nothing_moves() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut clock = Clock::default();
        assert_eq!(clock.tick(true, at(0)), 0.);
        assert_eq!(clock.tick(true, at(50)), 0.05);
        assert_eq!(clock.tick(false, at(60)), 0.05);
        // However long it was held, it goes on from there.
        assert_eq!(clock.tick(true, at(90_000)), 0.05);
        assert_eq!(clock.tick(true, at(90_050)), 0.1);
        // And a frame that came late does not make the snow jump.
        assert_eq!(clock.tick(true, at(99_000)), 0.2);
    }

    #[test]
    fn the_bundled_picture_is_whole() {
        let picture = bough().expect("the picture and its mask are read");
        let wide = picture.width() as f32 / picture.height() as f32;
        assert!((wide - WIDE).abs() < 0.01, "{wide}");
        // The bauble is there and what is beside it is not.
        let alpha = |x: f32, y: f32| {
            let at = |part: f32, of: u32| (part * of as f32) as u32;
            picture
                .get_pixel(at(x, picture.width()), at(y, picture.height()))
                .0[3]
        };
        assert_eq!(alpha(0.5, 0.7), 255);
        assert_eq!(alpha(0.02, 0.98), 0);
        assert!(BULBS.len() >= 20);
        for (x, y) in BULBS {
            assert!((0. ..=1.).contains(x) && (-0.1..=1.).contains(y));
        }
    }
}

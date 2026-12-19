//! How long a window full of glass takes to draw, with bending on and off and the Liquid Glass
//! slider at clear and tinted.
//!
//! Run under a display with the renderer to measure, for example:
//!
//! ```sh
//! GSK_RENDERER=gl xvfb-run -a cargo test glass_draw_cost -- --ignored --nocapture
//! ```
//!
//! It prints the median and 95th-percentile time to snapshot and render the whole window, what
//! the glass adds over the same window without it, and where Liquid Glass spends its share. It
//! fails only past a generous ceiling. Software GL makes every number larger than a real GPU
//! would, and changes which setting is cheaper (at 2x on llvmpipe the frosted glass of bending
//! off costs more than SparkGlass), so compare rows from the same machine rather than with a
//! frame budget.

use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{cairo, glib, graphene};

use crate::glass::{self, GlassFrame, GlassKind};
use crate::liquid_glass;

const WIDTH: i32 = 1180;
const HEIGHT: i32 = 780;
const WARM_UP: usize = 5;
const SAMPLES: usize = 40;
/// A frame that takes longer than this on any setting is a regression, even on software GL.
const CEILING: Duration = Duration::from_millis(1500);

/// One measured setting.
struct Row {
    label: &'static str,
    median: Duration,
    p95: Duration,
    /// Mean time per frame in each Liquid Glass phase, all surfaces together.
    phases: [Duration; 4],
}

fn pump(for_how_long: Duration) {
    let context = glib::MainContext::default();
    let until = Instant::now() + for_how_long;
    while Instant::now() < until {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A busy backdrop: a diagonal gradient with discs and bars, so blur and refraction have edges
/// to work on.
fn draw_backdrop(context: &cairo::Context, width: i32, height: i32) {
    let (w, h) = (f64::from(width), f64::from(height));
    let sky = cairo::LinearGradient::new(0.0, 0.0, w, h);
    sky.add_color_stop_rgb(0.0, 0.16, 0.30, 0.62);
    sky.add_color_stop_rgb(0.5, 0.62, 0.22, 0.44);
    sky.add_color_stop_rgb(1.0, 0.95, 0.62, 0.20);
    context.set_source(&sky).unwrap();
    context.paint().unwrap();
    for index in 0..24 {
        let i = f64::from(index);
        context.set_source_rgba((i * 0.13) % 1.0, (i * 0.29) % 1.0, (i * 0.47) % 1.0, 0.85);
        context.arc(
            (i * 97.0) % w,
            (i * 61.0) % h,
            18.0 + (i * 7.0) % 40.0,
            0.0,
            std::f64::consts::TAU,
        );
        context.fill().unwrap();
        context.rectangle(0.0, (i * 33.0) % h, w, 3.0);
        context.fill().unwrap();
    }
}

fn glass(kind: GlassKind, backdrop: &gtk::DrawingArea, size: (i32, i32)) -> GlassFrame {
    let frame = GlassFrame::new(kind);
    frame.set_underlay(backdrop);
    frame.set_size_request(size.0, size.1);
    frame.set_child(&gtk::Label::new(Some("Glass")));
    frame
}

/// Places the glass the Home page shows: sidebar, search, toolbar buttons, a card and the
/// player capsule.
fn glass_layer(backdrop: &gtk::DrawingArea) -> (gtk::Fixed, Vec<GlassFrame>) {
    let layer = gtk::Fixed::new();
    let placements = [
        (GlassKind::Sidebar, (0, 0), (240, HEIGHT)),
        (GlassKind::SearchPill, (300, 20), (360, 40)),
        (GlassKind::Capsule, (980, 20), (100, 40)),
        (GlassKind::Circle, (1090, 20), (40, 40)),
        (GlassKind::Circle, (1040, 80), (40, 40)),
        (GlassKind::Card, (300, 200), (520, 220)),
        (GlassKind::SegmentedPill, (300, 90), (320, 36)),
        (GlassKind::PlayerPill, (300, 680), (780, 64)),
    ];
    let frames = placements
        .into_iter()
        .map(|(kind, (x, y), size)| {
            let frame = glass(kind, backdrop, size);
            layer.put(&frame, f64::from(x), f64::from(y));
            frame
        })
        .collect();
    (layer, frames)
}

/// Times snapshotting the window's content and rendering it to a texture, as a frame does.
fn measure(window: &gtk::Window, backdrop: &gtk::DrawingArea, label: &'static str) -> Row {
    glass::redraw_all();
    pump(Duration::from_millis(150));
    let renderer = window.renderer().expect("a realized window has a renderer");
    let child = window.child().unwrap();
    // Render at the window's scale, so a HiDPI run pays for the pixels a HiDPI screen shows.
    let scale = window.surface().map_or(1, |surface| surface.scale_factor()) as f32;
    let bounds = graphene::Rect::new(0.0, 0.0, WIDTH as f32 * scale, HEIGHT as f32 * scale);
    let mut times = Vec::with_capacity(SAMPLES);
    for round in 0..WARM_UP + SAMPLES {
        if round == WARM_UP {
            liquid_glass::profile::take();
        }
        // Throw away every cached drawing, as when the page under the glass scrolls or plays:
        // the backdrop repaints and each glass surface draws itself afresh.
        backdrop.queue_draw();
        glass::redraw_all();
        let started = Instant::now();
        let snapshot = gtk::Snapshot::new();
        snapshot.scale(scale, scale);
        window.snapshot_child(&child, &snapshot);
        let node = snapshot.to_node().expect("the window draws something");
        let texture = renderer.render_texture(&node, Some(&bounds));
        assert_eq!(texture.width(), (WIDTH as f32 * scale) as i32);
        if round >= WARM_UP {
            times.push(started.elapsed());
        }
    }
    times.sort();
    Row {
        label,
        median: times[times.len() / 2],
        p95: times[(times.len() * 95).div_ceil(100) - 1],
        phases: liquid_glass::profile::take().map(|spent| spent / SAMPLES as u32),
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[test]
#[ignore = "needs a display; run with --ignored under xvfb-run"]
fn glass_draw_cost() {
    let config = std::env::temp_dir().join(format!("goosic-glass-bench-{}", std::process::id()));
    std::fs::create_dir_all(config.join("goosic")).unwrap();
    std::env::set_var("XDG_CONFIG_HOME", &config);
    gtk::init().unwrap();

    let backdrop = gtk::DrawingArea::new();
    backdrop.set_content_width(WIDTH);
    backdrop.set_content_height(HEIGHT);
    backdrop.set_draw_func(|_, context, width, height| draw_backdrop(context, width, height));
    let (layer, frames) = glass_layer(&backdrop);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&backdrop));
    overlay.add_overlay(&layer);

    let window = gtk::Window::builder()
        .default_width(WIDTH)
        .default_height(HEIGHT)
        .resizable(false)
        .child(&overlay)
        .build();
    window.present();
    pump(Duration::from_millis(500));
    let renderer = window.renderer().unwrap().type_().name().to_string();
    // As the shell does: the software renderer gets flat glass, not live blur.
    glass::set_blur_enabled(glass::renderer_blurs(&renderer));
    let liquid = liquid_glass::available() && glass::blur_enabled();

    let mut rows = Vec::new();
    layer.set_visible(false);
    rows.push(measure(&window, &backdrop, "no glass"));
    layer.set_visible(true);
    for (label, bending, tint) in [
        ("bending on, tinted", true, 1.0),
        ("bending on, clear", true, 0.0),
        ("bending off, tinted", false, 1.0),
        ("bending off, clear", false, 0.0),
    ] {
        liquid_glass::set_bending_enabled(bending);
        liquid_glass::set_glass_tint(tint);
        rows.push(measure(&window, &backdrop, label));
    }

    let baseline = rows[0].median;
    println!(
        "\nglass draw cost: {renderer}, SparkGlass {}, {WIDTH}x{HEIGHT} at {}x, {} glass \
         surfaces, {SAMPLES} frames each",
        if liquid { "in use" } else { "not in use" },
        window.surface().map_or(1, |surface| surface.scale_factor()),
        frames.len()
    );
    println!(
        "{:<22}{:>10}{:>10}{:>14}",
        "setting", "median", "p95", "glass adds"
    );
    for row in &rows {
        println!(
            "{:<22}{:>8.1}ms{:>8.1}ms{:>12.1}ms",
            row.label,
            ms(row.median),
            ms(row.p95),
            ms(row.median.saturating_sub(baseline)),
        );
        assert!(
            row.p95 < CEILING,
            "{} took {:.0} ms at the 95th percentile",
            row.label,
            ms(row.p95)
        );
    }

    for row in rows
        .iter()
        .filter(|row| row.phases.iter().any(|spent| !spent.is_zero()))
    {
        let parts: Vec<String> = liquid_glass::profile::PHASES
            .iter()
            .zip(row.phases)
            .map(|(phase, spent)| format!("{phase} {:.1}ms", ms(spent)))
            .collect();
        println!("  {}: {}", row.label, parts.join(", "));
    }

    liquid_glass::set_bending_enabled(true);
    liquid_glass::set_glass_tint(1.0);
    window.destroy();
    let _ = std::fs::remove_dir_all(config);
}

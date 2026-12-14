//! Liquid Glass: SparkGlass drawing Goosic's glass surfaces on the GPU.
//!
//! SparkGlass (`spark_glass/`) is the material: refraction through a curved bezel, dispersion,
//! frost, the tint fills, the light band and the outline, tuned to the Figma "Liquid Glass -
//! Regular" component (light at 0° and 25%, refraction 70, depth 30, dispersion 20, frost 16 and
//! splay 20). This module is the host its architecture asks for: it owns a GDK GL context that
//! shares with GTK's, hands SparkGlass the scene behind a glass frame as its backdrop texture, and
//! gives the result back to GTK as a GL texture, so GSK composites it without copying.
//!
//! The backdrop is the one copy: GTK has no public way to hand a widget's rendering to another GL
//! context, so the slice behind each frame is rendered with the window's own renderer and uploaded.
//! That is why bending is a setting. With it off, or when no GL context can be had, `glass.rs`
//! draws its frosted GSK glass, which costs one blur node.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;

use glow::HasContext;
use gtk::prelude::*;
use gtk::{gdk, graphene};

use crate::spark_glass::gl::GlGlassRenderer;
use crate::spark_glass::glass::{
    preset, GlassGeometry, GlassInteraction, GlassQuality, GlassScene, GlassStyle, GlassSurface,
};

thread_local! {
    /// The listener's choice; `None` until first read from disk.
    static BENDING: Cell<Option<bool>> = const { Cell::new(None) };
    /// The listener's Liquid Glass tint, 0 clear to 1 tinted; `None` until first read from disk.
    static TINT: Cell<Option<f32>> = const { Cell::new(None) };
    static ENGINE: RefCell<EngineState> = const { RefCell::new(EngineState::Untried) };
    /// Renderers of frames that went away, kept for the next frame so pages that rebuild their
    /// toolbars do not compile SparkGlass's shaders again each time.
    static SPARE: RefCell<Vec<(GlGlassRenderer, glow::NativeTexture)>> = const { RefCell::new(Vec::new()) };
}

/// Where Liquid Glass spends a frame, for the glass speed check in `glass_bench.rs`. Only test
/// builds keep the tally; it measures time on the main thread, so a GPU that runs ahead shows
/// less here than it really spends.
#[cfg(test)]
pub(crate) mod profile {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    /// Rendering the page behind the glass, reading it back, uploading and drawing it with
    /// SparkGlass, and copying the result into a texture GTK can keep.
    pub const PHASES: [&str; 4] = ["render behind", "read back", "SparkGlass", "copy out"];

    thread_local! {
        static SPENT: RefCell<[Duration; 4]> = const { RefCell::new([Duration::ZERO; 4]) };
    }

    pub fn add(phase: usize, since: Instant) {
        SPENT.with(|spent| spent.borrow_mut()[phase] += since.elapsed());
    }

    /// The tally since the last take, which it clears.
    pub fn take() -> [Duration; 4] {
        SPENT.with(|spent| std::mem::take(&mut *spent.borrow_mut()))
    }
}

/// Marks the end of a Liquid Glass phase in test builds; nothing in the app.
macro_rules! phase {
    ($index:expr, $since:expr) => {
        #[cfg(test)]
        $crate::liquid_glass::profile::add($index, $since);
        #[cfg(not(test))]
        let _ = &$since;
    };
}
pub(crate) use phase;

/// How many spare renderers to keep; past this a dropped frame frees its GL objects.
const SPARE_LIMIT: usize = 8;

/// At the clear end of the Liquid Glass slider, the share of the Figma frost and fill glass keeps:
/// enough frost that text on it stays readable, little enough fill that the backdrop's colour shows.
const CLEAR_FROST: f32 = 0.4;
const CLEAR_FILL: f32 = 0.15;

const BENDING_FILE: &str = "glass_bending";
const TINT_FILE: &str = "glass_tint";

/// GL objects GTK let go of, waiting for the next draw to delete them in the engine's context.
/// A release callback may not hold the engine, which is not `Send`, so it leaves the ids here.
static RELEASED: Mutex<Vec<(u32, usize)>> = Mutex::new(Vec::new());

enum EngineState {
    Untried,
    Ready(Rc<Engine>),
    Failed,
}

struct Engine {
    context: gdk::GLContext,
    gl: glow::Context,
}

/// How SparkGlass should draw one glass surface. Lengths are in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub style: GlassStyle,
    pub dark: bool,
    /// Corner radius of the shape.
    pub radius: f32,
    /// Figma's corner smoothing: 0 is circular, 0.6 is the iOS squircle.
    pub smoothing: f32,
    /// Device pixels per logical pixel; the Figma lengths scale by it.
    pub scale: f32,
    /// The Liquid Glass slider: 0 clear, 1 tinted (the Figma material). See [`glass_tint`].
    pub tint: f32,
}

/// Whether the listener wants glass to bend light. On unless they turned it off.
pub fn bending_enabled() -> bool {
    BENDING.with(|bending| {
        bending.get().unwrap_or_else(|| {
            let enabled = read_bending_preference();
            bending.set(Some(enabled));
            enabled
        })
    })
}

/// Turns glass bending on or off and remembers it; the caller redraws the glass.
pub fn set_bending_enabled(enabled: bool) {
    BENDING.with(|bending| bending.set(Some(enabled)));
    write_bending_preference(enabled);
}

/// How tinted the listener wants glass, from 0 (clear: little frost or fill, the most of what is
/// behind showing through) to 1 (tinted: the Figma material, frosted and filled). Tinted unless
/// they moved the Liquid Glass slider in Settings.
pub fn glass_tint() -> f32 {
    TINT.with(|tint| {
        tint.get().unwrap_or_else(|| {
            let value = parse_tint(
                std::fs::read_to_string(preference_path(TINT_FILE))
                    .ok()
                    .as_deref(),
            );
            tint.set(Some(value));
            value
        })
    })
}

/// Sets and remembers the Liquid Glass tint; the caller redraws the glass.
pub fn set_glass_tint(value: f32) {
    let value = value.clamp(0.0, 1.0);
    TINT.with(|tint| tint.set(Some(value)));
    write_preference(TINT_FILE, &format!("{value:.2}\n"));
}

/// How far `tint` takes a value from its clear end to the designed (tinted) value.
pub fn toward_tinted(tint: f32, clear: f32, tinted: f32) -> f32 {
    clear + (tinted - clear) * tint.clamp(0.0, 1.0)
}

/// False once this machine turned out not to give Goosic a GL context SparkGlass can draw in.
pub fn available() -> bool {
    ENGINE.with(|engine| !matches!(*engine.borrow(), EngineState::Failed))
}

/// The SparkGlass parameters for `material`, from the Figma component. Frost and the tint follow
/// SparkGlass's size classes; refraction, depth, dispersion and light are the same on every glass.
pub fn surface(material: Material, center: (f32, f32), size: (f32, f32)) -> GlassSurface {
    let (mut glass, mut optics, mut lighting) = preset(material.style, material.dark);
    let scale = material.scale.max(1.0);
    glass.frost_radius *= scale * toward_tinted(material.tint, CLEAR_FROST, 1.0);
    glass.tint_opacity *= toward_tinted(material.tint, CLEAR_FILL, 1.0);
    optics.depth *= scale;
    // The drop shadow is drawn by GSK under the glass: SparkGlass's would be clipped with the
    // rest of what it draws outside the shape.
    lighting.shadow_strength = 0.0;
    GlassSurface {
        id: 1,
        geometry: GlassGeometry::RoundedRect {
            center: glam::vec2(center.0, center.1),
            size: glam::vec2(size.0, size.1),
            radius: material.radius,
            smoothing: material.smoothing,
        },
        material: glass,
        optics,
        lighting,
        interaction: GlassInteraction::Idle,
        style: material.style,
    }
}

/// One glass frame's SparkGlass renderer, sized to the slice of window it draws.
pub struct FrameGlass {
    engine: Rc<Engine>,
    /// Always `Some` until the frame is dropped and hands it to the spares.
    renderer: Option<GlGlassRenderer>,
    backdrop: glow::NativeTexture,
    backdrop_size: (i32, i32),
}

impl FrameGlass {
    /// A renderer in the shared engine, or `None` when this machine cannot run SparkGlass.
    pub fn new(display: &gdk::Display) -> Option<FrameGlass> {
        let engine = engine(display)?;
        if let Some((renderer, backdrop)) = SPARE.with(|spare| spare.borrow_mut().pop()) {
            return Some(FrameGlass {
                engine,
                renderer: Some(renderer),
                backdrop,
                backdrop_size: (0, 0),
            });
        }
        engine.context.make_current();
        let gl = &engine.gl;
        let renderer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            GlGlassRenderer::new(gl, 1.0, 1.0)
        }));
        let Ok(renderer) = renderer else {
            give_up("SparkGlass's shaders did not build");
            return None;
        };
        let backdrop = unsafe { gl.create_texture() }.ok()?;
        Some(FrameGlass {
            engine,
            renderer: Some(renderer),
            backdrop,
            backdrop_size: (0, 0),
        })
    }

    /// Draws `material` over `backdrop`, the window behind the frame, and returns the result as a
    /// texture the same size. `shape` is the glass's rectangle inside it, in device pixels.
    pub fn draw(
        &mut self,
        backdrop: &gdk::Texture,
        shape: graphene::Rect,
        material: Material,
    ) -> Option<gdk::Texture> {
        let (width, height) = (backdrop.width(), backdrop.height());
        if width <= 0 || height <= 0 {
            return None;
        }
        self.engine.context.make_current();
        let gl = &self.engine.gl;
        delete_released(gl);
        let renderer = self.renderer.as_mut()?;

        let started = std::time::Instant::now();
        let mut downloader = gdk::TextureDownloader::new(backdrop);
        downloader.set_format(gdk::MemoryFormat::R8g8b8a8Premultiplied);
        let (bytes, stride) = downloader.download_bytes();
        let pixels = bottom_up(&bytes, stride, width as usize, height as usize);
        phase!(1, started);
        let started = std::time::Instant::now();

        let output = unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.backdrop));
            if self.backdrop_size == (width, height) {
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    width,
                    height,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(&pixels),
                );
            } else {
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    width,
                    height,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    Some(&pixels),
                );
                for (parameter, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
                }
                self.backdrop_size = (width, height);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);

            let (w, h) = (width as f32, height as f32);
            renderer.resize_if_needed(gl, w, h);
            renderer.draw_backdrop(gl, self.backdrop, glam::vec2(w, h));
            let center = (
                shape.x() + shape.width() / 2.0,
                shape.y() + shape.height() / 2.0,
            );
            let mut scene = GlassScene::new(vec![surface(
                material,
                center,
                (shape.width(), shape.height()),
            )]);
            scene.quality = GlassQuality::High;
            renderer.render(gl, &scene);
            let output = renderer.output_texture();
            phase!(2, started);
            let started = std::time::Instant::now();
            let copied = self.copy_out(gl, output, width, height);
            phase!(3, started);
            copied
        };
        gdk::GLContext::clear_current();
        output
    }

    /// Copies SparkGlass's output into a texture of its own, top row first, because GTK keeps
    /// the texture after this frame and SparkGlass draws the next one into the same target.
    unsafe fn copy_out(
        &self,
        gl: &glow::Context,
        output: glow::NativeTexture,
        width: i32,
        height: i32,
    ) -> Option<gdk::Texture> {
        unsafe {
            let texture = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width,
                height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                None,
            );
            for (parameter, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);

            let read = gl.create_framebuffer().ok()?;
            let draw = gl.create_framebuffer().ok()?;
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(read));
            gl.framebuffer_texture_2d(
                glow::READ_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(output),
                0,
            );
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(draw));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            gl.blit_framebuffer(
                0,
                0,
                width,
                height,
                0,
                height,
                width,
                0,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.delete_framebuffer(read);
            gl.delete_framebuffer(draw);
            let sync = gl
                .fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0)
                .ok()
                .map(|sync| sync.0 as usize)
                .unwrap_or(0);
            gl.flush();

            let id = texture.0.get();
            let builder = gdk::GLTextureBuilder::new()
                .set_context(Some(&self.engine.context))
                .set_id(id)
                .set_width(width)
                .set_height(height)
                .set_format(gdk::MemoryFormat::R8g8b8a8Premultiplied)
                .set_sync((sync != 0).then_some(sync as *const std::ffi::c_void));
            Some(builder.build_with_release_func(move || {
                if let Ok(mut released) = RELEASED.lock() {
                    released.push((id, sync));
                }
            }))
        }
    }
}

impl Drop for FrameGlass {
    fn drop(&mut self) {
        let Some(renderer) = self.renderer.take() else {
            return;
        };
        let kept = SPARE.with(|spare| {
            let mut spare = spare.borrow_mut();
            if spare.len() < SPARE_LIMIT {
                spare.push((renderer, self.backdrop));
                None
            } else {
                Some(renderer)
            }
        });
        if let Some(renderer) = kept {
            self.engine.context.make_current();
            unsafe {
                renderer.destroy(&self.engine.gl);
                self.engine.gl.delete_texture(self.backdrop);
            }
            gdk::GLContext::clear_current();
        }
    }
}

/// The shared engine, made on first use.
fn engine(display: &gdk::Display) -> Option<Rc<Engine>> {
    ENGINE.with(|state| {
        let mut state = state.borrow_mut();
        match &*state {
            EngineState::Ready(engine) => return Some(engine.clone()),
            EngineState::Failed => return None,
            EngineState::Untried => {}
        }
        match create_engine(display) {
            Ok(engine) => {
                let engine = Rc::new(engine);
                *state = EngineState::Ready(engine.clone());
                Some(engine)
            }
            Err(reason) => {
                eprintln!("goosic: Liquid Glass is off: {reason}; glass stays frosted");
                *state = EngineState::Failed;
                None
            }
        }
    })
}

fn create_engine(display: &gdk::Display) -> Result<Engine, String> {
    let context = display
        .create_gl_context()
        .map_err(|error| format!("no GL context ({error})"))?;
    context
        .realize()
        .map_err(|error| format!("the GL context did not start ({error})"))?;
    context.make_current();
    let gl = unsafe { glow::Context::from_loader_function(gl_proc) };
    let version = gl.version();
    let usable = if version.is_embedded {
        version.major >= 3
    } else {
        (version.major, version.minor) >= (3, 2)
    };
    gdk::GLContext::clear_current();
    if !usable {
        return Err(format!(
            "GL {}.{} is older than SparkGlass needs",
            version.major, version.minor
        ));
    }
    Ok(Engine { context, gl })
}

fn give_up(reason: &str) {
    eprintln!("goosic: Liquid Glass is off: {reason}; glass stays frosted");
    ENGINE.with(|state| *state.borrow_mut() = EngineState::Failed);
}

/// Deletes what GTK released since the last draw. The engine's context must be current.
fn delete_released(gl: &glow::Context) {
    let released = match RELEASED.lock() {
        Ok(mut released) => std::mem::take(&mut *released),
        Err(_) => return,
    };
    for (id, sync) in released {
        unsafe {
            if let Some(id) = std::num::NonZeroU32::new(id) {
                gl.delete_texture(glow::NativeTexture(id));
            }
            if sync != 0 {
                gl.delete_sync(glow::NativeFence(sync as _));
            }
        }
    }
}

/// Resolves a GL entry point through libepoxy, which GTK already uses and which knows whether
/// this context is GLX or EGL. Epoxy keeps each entry point in a global named `epoxy_<name>`.
fn gl_proc(name: &str) -> *const std::ffi::c_void {
    extern "C" {
        fn dlsym(
            handle: *mut std::ffi::c_void,
            symbol: *const std::ffi::c_char,
        ) -> *mut std::ffi::c_void;
    }
    let Ok(symbol) = std::ffi::CString::new(format!("epoxy_{name}")) else {
        return std::ptr::null();
    };
    // A null handle is RTLD_DEFAULT on glibc: every library already loaded, GTK's epoxy included.
    let slot = unsafe { dlsym(std::ptr::null_mut(), symbol.as_ptr()) };
    if slot.is_null() {
        return std::ptr::null();
    }
    unsafe { *(slot as *const *const std::ffi::c_void) }
}

/// Rows of an RGBA download in GL's order, bottom row first, without the stride's padding.
fn bottom_up(bytes: &[u8], stride: usize, width: usize, height: usize) -> Vec<u8> {
    let row = width * 4;
    let mut out = Vec::with_capacity(row * height);
    for y in (0..height).rev() {
        let start = y * stride;
        out.extend_from_slice(&bytes[start..start + row]);
    }
    out
}

fn preference_path(name: &str) -> PathBuf {
    gtk::glib::user_config_dir().join("goosic").join(name)
}

fn read_bending_preference() -> bool {
    parse_bending(
        std::fs::read_to_string(preference_path(BENDING_FILE))
            .ok()
            .as_deref(),
    )
}

/// On unless the file says `0`: a missing or unreadable file keeps the designed look.
fn parse_bending(text: Option<&str>) -> bool {
    text.is_none_or(|text| text.trim() != "0")
}

/// Tinted (1) unless the file holds a number; out-of-range numbers are brought into range.
fn parse_tint(text: Option<&str>) -> f32 {
    text.and_then(|text| text.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .map_or(1.0, |value| value.clamp(0.0, 1.0))
}

fn write_bending_preference(enabled: bool) {
    write_preference(BENDING_FILE, if enabled { "1\n" } else { "0\n" });
}

fn write_preference(name: &str, text: &str) {
    let path = preference_path(name);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn material(style: GlassStyle, dark: bool) -> Material {
        Material {
            style,
            dark,
            radius: 20.0,
            smoothing: 0.6,
            scale: 2.0,
            tint: 1.0,
        }
    }

    #[test]
    fn clear_glass_keeps_less_frost_and_fill() {
        let tinted = surface(material(GlassStyle::Regular, false), (0.0, 0.0), (1.0, 1.0));
        let clear = surface(
            Material {
                tint: 0.0,
                ..material(GlassStyle::Regular, false)
            },
            (0.0, 0.0),
            (1.0, 1.0),
        );
        assert_eq!(tinted.material.tint_opacity, 1.0);
        assert_eq!(clear.material.tint_opacity, CLEAR_FILL);
        assert_eq!(clear.material.frost_radius, 32.0 * CLEAR_FROST);
        // Clear glass still bends light the same way.
        assert_eq!(
            clear.optics.refraction_strength,
            tinted.optics.refraction_strength
        );
        assert_eq!(clear.optics.depth, tinted.optics.depth);
    }

    #[test]
    fn glass_carries_the_figma_light_and_optics() {
        let glass = surface(
            material(GlassStyle::Regular, false),
            (50.0, 30.0),
            (100.0, 40.0),
        );
        assert_eq!(glass.lighting.angle_degrees, 0.0);
        assert_eq!(glass.lighting.intensity, 0.25);
        assert_eq!(glass.lighting.splay, 0.2);
        assert_eq!(glass.optics.dispersion, 0.2);
        // Depth 30 and frost 16 are logical pixels; the scene is drawn in device pixels.
        assert_eq!(glass.optics.depth, 60.0);
        assert_eq!(glass.material.frost_radius, 32.0);
        assert!(!glass.material.dark_tint);
        assert_eq!(glass.lighting.shadow_strength, 0.0);
    }

    #[test]
    fn dark_glass_uses_the_dark_tint() {
        let glass = surface(material(GlassStyle::Regular, true), (0.0, 0.0), (1.0, 1.0));
        assert!(glass.material.dark_tint);
    }

    #[test]
    fn bending_is_on_unless_turned_off() {
        assert!(parse_bending(None));
        assert!(parse_bending(Some("1\n")));
        assert!(parse_bending(Some("")));
        assert!(!parse_bending(Some("0\n")));
    }

    #[test]
    fn tint_is_tinted_unless_set() {
        assert_eq!(parse_tint(None), 1.0);
        assert_eq!(parse_tint(Some("junk")), 1.0);
        assert_eq!(parse_tint(Some("NaN")), 1.0);
        assert_eq!(parse_tint(Some("0.25\n")), 0.25);
        assert_eq!(parse_tint(Some("4")), 1.0);
        assert_eq!(parse_tint(Some("-1")), 0.0);
        assert_eq!(toward_tinted(0.0, CLEAR_FILL, 1.0), CLEAR_FILL);
        assert_eq!(toward_tinted(1.0, CLEAR_FILL, 1.0), 1.0);
        assert_eq!(toward_tinted(0.5, 0.0, 1.0), 0.5);
    }

    #[test]
    fn downloads_are_flipped_and_unpadded_for_gl() {
        // Two rows of one pixel each, padded to a stride of eight bytes.
        let bytes = [1, 1, 1, 1, 9, 9, 9, 9, 2, 2, 2, 2, 9, 9, 9, 9];
        assert_eq!(bottom_up(&bytes, 8, 1, 2), vec![2, 2, 2, 2, 1, 1, 1, 1]);
    }

    #[test]
    fn shaders_restate_for_desktop_gl() {
        let fragment = crate::spark_glass::gl::desktop_glsl_for_tests(
            false,
            "#version 100\nprecision highp float;\nvarying vec2 v_uv;\nuniform sampler2D Texture;\n\
             void main() { gl_FragColor = texture2D(Texture, v_uv); }\n",
        );
        assert!(fragment.starts_with("#version 150\nout vec4 goosic_frag_color;\n"));
        assert!(fragment.contains("in vec2 v_uv;"));
        assert!(fragment.contains("goosic_frag_color = texture(Texture, v_uv);"));
        assert!(!fragment.contains("#version 100"));
        let vertex = crate::spark_glass::gl::desktop_glsl_for_tests(
            true,
            "#version 100\nattribute vec2 a_uv;\nvarying vec2 v_uv;\n",
        );
        assert!(vertex.contains("in vec2 a_uv;"));
        assert!(vertex.contains("out vec2 v_uv;"));
    }
}

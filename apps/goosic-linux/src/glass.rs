//! Real frosted-glass blur container for GTK 4 frames.
//!
//! GTK 4 CSS has no `backdrop-filter: blur()`, so this widget captures the sibling scene behind
//! it inside GSK's render graph (`push_rounded_clip` -> `push_blur` -> translated underlay
//! snapshot) and composites a frosted veil, top specular highlight and subtle rim border before
//! snapshotting its child controls on top.
//!
//! High-contrast mode bypasses blur and transparency completely to draw solid, crisp surfaces.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use crate::liquid_glass::{FrameGlass, Material};
use spark_glass::GlassStyle;

thread_local! {
    /// Prevents recursive glass snapshots if an underlay ever references a widget containing glass.
    static IN_GLASS_SNAPSHOT: Cell<bool> = const { Cell::new(false) };
    /// Whether live blur is affordable: false once the window turns out to be drawn by GTK's
    /// software renderer.
    static BLUR: Cell<bool> = const { Cell::new(true) };
    /// Every glass frame, so a change of material can redraw them all.
    static FRAMES: RefCell<Vec<glib::WeakRef<GlassFrame>>> = const { RefCell::new(Vec::new()) };
    /// The main window's page scene, which menus bend and blur as the window's own glass does.
    static WINDOW_SCENE: glib::WeakRef<gtk::Widget> = glib::WeakRef::new();
}

/// Records the main window's page scene, the backdrop menus draw their glass over.
pub fn set_window_scene(scene: &impl IsA<gtk::Widget>) {
    WINDOW_SCENE.with(|weak| weak.set(Some(scene.upcast_ref())));
}

/// The main window's page scene, once the shell has built it.
pub fn window_scene() -> Option<gtk::Widget> {
    WINDOW_SCENE.with(|weak| weak.upgrade())
}

/// How far past its own edges a Liquid Glass frame reads the window behind it, in logical pixels,
/// so refraction near the rim bends real content in instead of a clamped edge.
const LIQUID_MARGIN: f32 = 8.0;

/// How far past the shape the Liquid Glass result is kept, in device pixels, so SparkGlass's
/// half-pixel outline shows. Any wider and the copy of the window behind the glass shows as a
/// ring wherever it differs from what the window really draws there, such as under a scrim.
const LIQUID_RIM_PX: f32 = 1.0;

/// On a HiDPI screen, the share of its pixels SparkGlass draws at. Glass is mostly blurred
/// backdrop, so drawing it a little below the screen's density and letting GSK scale it up costs
/// far less (about half the pixels at 2x) and only softens its rim a touch.
const HIDPI_LIQUID_SHARE: f32 = 0.75;

/// On a screen of 2x or more, the share of its density frosted glass blurs at: half, so a 2x
/// screen blurs a 1x copy of the backdrop with half the radius in pixels, about an eighth of the
/// work. A blur hides the lost detail.
const HIDPI_FROST_SHARE: f32 = 0.5;

/// The scale frosted glass blurs at on a screen of `display` device pixels per logical pixel, or
/// `None` below 2x, where it blurs in place at the screen's own.
fn frost_render_scale(display: f32) -> Option<f32> {
    (display >= 2.0).then_some(display * HIDPI_FROST_SHARE)
}

/// The backdrop behind a frosted frame, blurred: what part of the underlay to read, from where,
/// and how much to blur it.
struct Frost<'a> {
    underlay: &'a gtk::Widget,
    parent: &'a gtk::Widget,
    /// Where the underlay starts, relative to the frame.
    offset: graphene::Point,
    radius: f32,
    /// The opaque colour under the backdrop, so transparent parts blur to it and not to black.
    base: gdk::RGBA,
    /// The frame's bounds grown by the blur radius, in the frame's coordinates.
    sample: graphene::Rect,
}

impl Frost<'_> {
    fn append(&self, snapshot: &gtk::Snapshot) {
        snapshot.push_blur(f64::from(self.radius));
        snapshot.push_clip(&self.sample);
        snapshot.append_color(&self.base, &self.sample);
        snapshot.save();
        snapshot.translate(&self.offset);
        self.parent.snapshot_child(self.underlay, snapshot);
        snapshot.restore();
        snapshot.pop();
        snapshot.pop();
    }
}

/// The scale SparkGlass draws at for a surface of `display` device pixels per logical pixel: the
/// screen's own below 2x, and from 2x up the HiDPI share of it.
fn liquid_render_scale(display: f32) -> f32 {
    if display >= 2.0 {
        display * HIDPI_LIQUID_SHARE
    } else {
        display
    }
}

/// At the clear end of the Liquid Glass slider, the share of its blur and veil frosted glass keeps.
const CLEAR_BLUR: f32 = 0.5;
const CLEAR_VEIL: f32 = 0.35;

/// Redraws every glass frame, for when the glass material itself changed.
pub fn redraw_all() {
    FRAMES.with(|frames| {
        frames.borrow_mut().retain(|weak| {
            if let Some(frame) = weak.upgrade() {
                frame.queue_draw();
                true
            } else {
                false
            }
        });
    });
}

/// Whether GTK draws on the GPU with the renderer it picked for a window. Frosted glass renders the
/// page behind every glass surface again and blurs it, so one frame draws the page several times.
/// A GPU absorbs that; GTK's Cairo renderer does it on the main thread, which made the window lag
/// and starved the audio of the official player until it underflowed. Without a GPU, the glass is
/// drawn as solid neutral tints in the same palette instead, and the backdrops hold still.
pub fn renderer_blurs(renderer_type: &str) -> bool {
    renderer_type != "GskCairoRenderer"
}

/// Records whether live blur is affordable; see [`renderer_blurs`].
pub fn set_blur_enabled(enabled: bool) {
    BLUR.with(|blur| blur.set(enabled));
}

/// Whether glass, the artwork backdrop and the swaying cover behind the full player and Mini
/// Player may use live blur and motion.
pub fn blur_enabled() -> bool {
    BLUR.with(Cell::get)
}

/// The floating sidebar's corner radius, round enough to sit with the capsule buttons.
pub const SIDEBAR_RADIUS: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassKind {
    /// The docked sidebar, floating in from the window's edges with round corners.
    Sidebar,
    /// Narrow overlay drawer sidebar over page content.
    SidebarOverlay,
    /// The sidebar folded to its icon rail: a floating rounded panel, as Windows' rail.
    SidebarRail,
    /// Right-hand Lyrics / Up Next side panel.
    SidePanel,
    /// Floating bottom playback capsule (full pill).
    #[default]
    PlayerPill,
    /// Narrow two-row floating playback capsule.
    PlayerStacked,
    /// Floating transparent Search entry pill.
    SearchPill,
    /// Linked segmented category selector pill.
    SegmentedPill,
    /// Immersive or floating glass capsule (Full Player / Mini Player chrome, sidebar toggle).
    Capsule,
    /// Circular frosted icon button (Like, More, Artist Hero About/Subscribe).
    Circle,
    /// The Full Player's clear glass capsule, as Music draws its full-screen chrome: a light
    /// wash and rim over the backdrop, never a dark plate.
    ClearCapsule,
    /// The Full Player's clear glass circle (Like, More), to match its capsules.
    ClearCircle,
    /// Rounded glass card (Find bar, inline notices, settings card).
    Card,
    /// A menu or pop-up list in its own popover surface, as macOS draws its menus: rounded
    /// Liquid Glass a little more tinted than a card, so its rows stay legible over anything.
    /// The popover's CSS draws its shadow, since the shadow decides the popover surface's size.
    Menu,
}

impl GlassKind {
    fn blur_radius(self) -> f32 {
        match self {
            Self::Sidebar => 28.0,
            Self::SidebarOverlay | Self::SidePanel => 34.0,
            Self::SidebarRail => 28.0,
            Self::PlayerPill | Self::PlayerStacked => 32.0,
            Self::SearchPill => 28.0,
            Self::SegmentedPill => 24.0,
            Self::Capsule | Self::ClearCapsule => 26.0,
            Self::Circle | Self::ClearCircle => 22.0,
            Self::Card | Self::Menu => 24.0,
        }
    }

    fn corner_radius(self, width: f32, height: f32) -> f32 {
        match self {
            Self::SidePanel => 0.0,
            // The sidebar floats in from the window's edges with round corners, as the Mac's does,
            // and the rail is a full capsule like the round glass buttons.
            Self::Sidebar | Self::SidebarOverlay => SIDEBAR_RADIUS.min(width / 2.0),
            Self::SidebarRail => width.min(height) / 2.0,
            Self::PlayerPill
            | Self::SearchPill
            | Self::SegmentedPill
            | Self::Capsule
            | Self::Circle
            | Self::ClearCapsule
            | Self::ClearCircle => height / 2.0,
            Self::PlayerStacked => 26.0_f32.min(height / 2.0),
            Self::Card => 14.0_f32.min(height / 2.0),
            Self::Menu => 12.0_f32.min(height / 2.0),
        }
    }

    fn tint(self, light: bool) -> gdk::RGBA {
        match (self, light) {
            (Self::Sidebar | Self::SidebarRail, false) => gdk::RGBA::new(0.149, 0.145, 0.149, 0.90),
            (Self::Sidebar | Self::SidebarRail, true) => gdk::RGBA::new(0.953, 0.953, 0.965, 0.62),
            (Self::SidebarOverlay, false) => gdk::RGBA::new(0.149, 0.145, 0.149, 0.94),
            (Self::SidebarOverlay, true) => gdk::RGBA::new(0.953, 0.953, 0.965, 0.80),
            (Self::SidePanel, false) => gdk::RGBA::new(0.149, 0.145, 0.149, 0.90),
            (Self::SidePanel, true) => gdk::RGBA::new(0.953, 0.953, 0.965, 0.78),
            (Self::PlayerPill | Self::PlayerStacked, false) => {
                gdk::RGBA::new(0.17, 0.17, 0.17, 0.86)
            }
            (Self::PlayerPill | Self::PlayerStacked, true) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.68),
            (Self::SearchPill, false) => gdk::RGBA::new(0.20, 0.20, 0.20, 0.52),
            (Self::SearchPill, true) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.70),
            (Self::SegmentedPill, false) => gdk::RGBA::new(0.20, 0.20, 0.20, 0.54),
            (Self::SegmentedPill, true) => gdk::RGBA::new(0.953, 0.953, 0.965, 0.68),
            (Self::Capsule, _) => gdk::RGBA::new(0.13, 0.13, 0.13, 0.34),
            (Self::Circle, _) => gdk::RGBA::new(0.13, 0.13, 0.13, 0.30),
            (Self::ClearCapsule | Self::ClearCircle, _) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.10),
            (Self::Card, false) => gdk::RGBA::new(0.157, 0.157, 0.157, 0.56),
            (Self::Card, true) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.72),
            (Self::Menu, false) => gdk::RGBA::new(0.157, 0.157, 0.165, 0.74),
            (Self::Menu, true) => gdk::RGBA::new(0.976, 0.976, 0.984, 0.80),
        }
    }

    fn specular_top(self, light: bool) -> gdk::RGBA {
        match (self, light) {
            (Self::Sidebar | Self::SidebarOverlay | Self::SidebarRail | Self::SidePanel, _) => {
                gdk::RGBA::new(1.0, 1.0, 1.0, 0.04)
            }
            (Self::Capsule | Self::Circle, _) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.14),
            (Self::ClearCapsule | Self::ClearCircle, _) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.16),
            (_, false) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.06),
            (_, true) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.36),
        }
    }

    fn border(self, light: bool) -> ([f32; 4], gdk::RGBA) {
        let color = match (self, light) {
            (Self::Capsule | Self::Circle, _) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.24),
            (Self::ClearCapsule | Self::ClearCircle, _) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.30),
            (_, false) => gdk::RGBA::new(1.0, 1.0, 1.0, 0.12),
            (_, true) => gdk::RGBA::new(0.0, 0.0, 0.0, 0.11),
        };
        let widths = match self {
            Self::SidePanel => [0.0, 0.0, 0.0, 1.0],
            _ => [1.0, 1.0, 1.0, 1.0],
        };
        (widths, color)
    }

    /// SparkGlass's size class: the Full Player's clear glass is its clear style; everything else
    /// is SparkGlass's Regular material, frost 28 at full tint.
    fn liquid_style(self) -> GlassStyle {
        match self {
            Self::ClearCapsule | Self::ClearCircle => GlassStyle::Thin,
            Self::Sidebar | Self::SidebarOverlay | Self::SidebarRail | Self::SidePanel => {
                GlassStyle::Navigation
            }
            _ => GlassStyle::Regular,
        }
    }

    /// Whether SparkGlass draws the dark tint. Clear glass sits on artwork and keeps the light one.
    fn liquid_dark(self, light: bool) -> bool {
        !light && !matches!(self, Self::ClearCapsule | Self::ClearCircle)
    }

    /// Figma corner smoothing: the iOS squircle on rounded shapes, square corners on panels.
    /// Continuous-corner smoothing for SparkGlass. Only cards get it: on a capsule or a circle it
    /// flattens the round ends into a squircle, which reads as a cut edge.
    fn liquid_smoothing(self) -> f32 {
        match self {
            Self::PlayerStacked | Self::Card | Self::Menu => 0.6,
            _ => 0.0,
        }
    }

    /// The drop shadow under floating Liquid Glass, as SparkGlass 0.2.0's shader draws it from
    /// native macOS captures: a panel-sized surface casts 0 16 with sigma 33.5 at 12.1% on light
    /// glass and 18.1% on dark, a control-sized one (88 px or less on its short side) a faint
    /// 1.26% with sigma 5.3, sizes in between blend, and the shadow fades out toward the clear end
    /// of the tint slider. Docked panels, clear glass and menus have none.
    fn liquid_shadow(
        self,
        light: bool,
        width: f32,
        height: f32,
        tint: f32,
    ) -> Option<(f32, f32, f32, gdk::RGBA)> {
        if matches!(
            self,
            Self::SidePanel | Self::ClearCapsule | Self::ClearCircle | Self::Menu
        ) {
            return None;
        }
        let t = ((width.min(height) - 88.0) / (498.0 - 88.0)).clamp(0.0, 1.0);
        let compact = 1.0 - t * t * (3.0 - 2.0 * t);
        let panel = if light { 0.121 } else { 0.181 };
        let alpha = tint.clamp(0.0, 1.0) * (panel + (0.0126 - panel) * compact);
        if alpha < 0.002 {
            return None;
        }
        let blur = 2.0 * (33.5 + (5.3 - 33.5) * compact);
        let color = gdk::RGBA::new(0.0, 0.0, 0.0, alpha);
        match self {
            Self::SidebarOverlay => Some((16.0, 0.0, blur, color)),
            _ => Some((0.0, 16.0, blur, color)),
        }
    }

    /// The opaque colour behind glass, so the window's own transparency never shows through.
    fn base(self, light: bool) -> gdk::RGBA {
        if matches!(self, Self::ClearCapsule | Self::ClearCircle) {
            gdk::RGBA::new(0.0, 0.0, 0.0, 0.0)
        } else if matches!(self, Self::Capsule | Self::Circle) {
            gdk::RGBA::new(0.07, 0.07, 0.07, 1.0)
        } else if light {
            gdk::RGBA::new(0.984, 0.984, 0.992, 1.0)
        } else {
            gdk::RGBA::new(0.118, 0.118, 0.118, 1.0)
        }
    }

    fn shadow(self, light: bool) -> Option<(f32, f32, f32, gdk::RGBA)> {
        let alpha = if light { 0.14 } else { 0.34 };
        match self {
            Self::PlayerPill | Self::PlayerStacked => {
                Some((0.0, 10.0, 28.0, gdk::RGBA::new(0.0, 0.0, 0.0, alpha)))
            }
            Self::SearchPill | Self::Capsule | Self::Card | Self::SidebarRail => {
                Some((0.0, 8.0, 22.0, gdk::RGBA::new(0.0, 0.0, 0.0, alpha * 0.85)))
            }
            Self::SegmentedPill | Self::Circle => {
                Some((0.0, 5.0, 16.0, gdk::RGBA::new(0.0, 0.0, 0.0, alpha * 0.72)))
            }
            Self::SidebarOverlay => Some((8.0, 0.0, 28.0, gdk::RGBA::new(0.0, 0.0, 0.0, alpha))),
            Self::Sidebar => Some((0.0, 8.0, 22.0, gdk::RGBA::new(0.0, 0.0, 0.0, alpha * 0.6))),
            Self::SidePanel | Self::ClearCapsule | Self::ClearCircle | Self::Menu => None,
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GlassFrame {
        pub child: RefCell<Option<gtk::Widget>>,
        pub underlay: glib::WeakRef<gtk::Widget>,
        pub kind: Cell<GlassKind>,
        pub light: Cell<bool>,
        pub high_contrast: Cell<bool>,
        /// Take light and high contrast from the window's classes at each draw, for glass that no
        /// `GlassGroup` keeps up to date (the Settings preview).
        pub follow_window: Cell<bool>,
        /// This frame's SparkGlass renderer, made on its first Liquid Glass draw.
        pub liquid: RefCell<Option<FrameGlass>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GlassFrame {
        const NAME: &'static str = "GoosicGlassFrame";
        type Type = super::GlassFrame;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BinLayout>();
            klass.set_css_name("goosic-glass");
        }
    }

    impl ObjectImpl for GlassFrame {
        fn dispose(&self) {
            if let Some(child) = self.child.borrow_mut().take() {
                child.unparent();
            }
            self.liquid.borrow_mut().take();
        }
    }

    impl GlassFrame {
        /// Where this frame sits in `underlay`'s coordinates. Within one window that is plain
        /// layout. A menu is a popover with its own surface, which GTK places relative to the
        /// window's surface, so its place over the page goes through GDK's popup position.
        /// `None` when the popover hangs off another window, which has no view of this scene.
        pub(super) fn underlay_bounds(&self, underlay: &gtk::Widget) -> Option<graphene::Rect> {
            let obj = self.obj();
            let native = obj.native()?;
            let underlay_native = underlay.native()?;
            if native == underlay_native {
                return obj.compute_bounds(underlay);
            }
            let surface = native.surface()?;
            let popup = surface.dynamic_cast_ref::<gdk::Popup>()?;
            if popup.parent() != underlay_native.surface() {
                return None;
            }
            let origin = graphene::Point::new(0.0, 0.0);
            let in_popover = obj.compute_point(&native, &origin)?;
            let in_window = underlay.compute_point(&underlay_native, &origin)?;
            let (popover_x, popover_y) = native.surface_transform();
            let (window_x, window_y) = underlay_native.surface_transform();
            Some(graphene::Rect::new(
                popup.position_x() as f32 + popover_x as f32 + in_popover.x()
                    - window_x as f32
                    - in_window.x(),
                popup.position_y() as f32 + popover_y as f32 + in_popover.y()
                    - window_y as f32
                    - in_window.y(),
                obj.width() as f32,
                obj.height() as f32,
            ))
        }

        /// Draws this frame as Liquid Glass with SparkGlass, when glass may bend light here, and
        /// says whether it did. The slice of window behind the frame becomes SparkGlass's
        /// backdrop; the result is kept to the shape and its outline, over GSK's drop shadow.
        /// On a screen of 2x or more, blurs the backdrop at a lower density in a texture of its
        /// own and lets GSK scale it up, which costs a fraction of blurring at the screen's
        /// density and looks the same once frosted. False when it can't, so the caller blurs
        /// in place.
        fn append_downscaled_frost(&self, snapshot: &gtk::Snapshot, frost: &Frost) -> bool {
            let obj = self.obj();
            let Some(native) = obj.native() else {
                return false;
            };
            let display_scale = native
                .surface()
                .map(|surface| surface.scale() as f32)
                .unwrap_or_else(|| obj.scale_factor() as f32);
            let Some(scale) = frost_render_scale(display_scale) else {
                return false;
            };
            let Some(renderer) = native.renderer() else {
                return false;
            };
            let sample = frost.sample;
            let offscreen = gtk::Snapshot::new();
            offscreen.scale(scale, scale);
            offscreen.translate(&graphene::Point::new(-sample.x(), -sample.y()));
            frost.append(&offscreen);
            let Some(node) = offscreen.to_node() else {
                return false;
            };
            let viewport = graphene::Rect::new(
                0.0,
                0.0,
                (sample.width() * scale).ceil(),
                (sample.height() * scale).ceil(),
            );
            let texture = renderer.render_texture(&node, Some(&viewport));
            snapshot.append_texture(&texture, &sample);
            true
        }

        fn snapshot_liquid(&self, snapshot: &gtk::Snapshot, width: f32, height: f32) -> bool {
            if !blur_enabled()
                || !crate::liquid_glass::bending_enabled()
                || !crate::liquid_glass::available()
                || IN_GLASS_SNAPSHOT.with(Cell::get)
            {
                return false;
            }
            let obj = self.obj();
            let Some(underlay) = self.underlay.upgrade() else {
                return false;
            };
            let (Some(underlay_parent), Some(rel), Some(native)) = (
                underlay.parent(),
                self.underlay_bounds(&underlay),
                obj.native(),
            ) else {
                return false;
            };
            let Some(renderer) = native.renderer() else {
                return false;
            };
            let display_scale = native
                .surface()
                .map(|surface| surface.scale() as f32)
                .unwrap_or_else(|| obj.scale_factor() as f32)
                .max(1.0);
            // SparkGlass draws at this scale; the clip below still follows the screen's pixels.
            let scale = liquid_render_scale(display_scale);
            let kind = self.kind.get();
            let light = self.light.get();
            let margin = LIQUID_MARGIN;
            let region = graphene::Rect::new(
                -margin,
                -margin,
                width + margin * 2.0,
                height + margin * 2.0,
            );

            let behind = gtk::Snapshot::new();
            behind.scale(scale, scale);
            behind.append_color(
                &kind.base(light),
                &graphene::Rect::new(0.0, 0.0, region.width(), region.height()),
            );
            behind.translate(&graphene::Point::new(margin - rel.x(), margin - rel.y()));
            IN_GLASS_SNAPSHOT.with(|busy| busy.set(true));
            underlay_parent.snapshot_child(&underlay, &behind);
            IN_GLASS_SNAPSHOT.with(|busy| busy.set(false));
            let Some(node) = behind.to_node() else {
                return false;
            };
            let viewport = graphene::Rect::new(
                0.0,
                0.0,
                (region.width() * scale).ceil(),
                (region.height() * scale).ceil(),
            );
            let started = std::time::Instant::now();
            let backdrop = renderer.render_texture(&node, Some(&viewport));
            crate::liquid_glass::phase!(0, started);

            let mut liquid = self.liquid.borrow_mut();
            if liquid.is_none() {
                *liquid = FrameGlass::new(&obj.display());
            }
            let Some(frame_glass) = liquid.as_mut() else {
                return false;
            };
            let radius = kind.corner_radius(width, height);
            let material = Material {
                style: kind.liquid_style(),
                dark: kind.liquid_dark(light),
                radius: radius * scale,
                smoothing: kind.liquid_smoothing(),
                scale,
                tint: crate::liquid_glass::glass_tint(),
            };
            let shape = graphene::Rect::new(
                margin * scale,
                margin * scale,
                width * scale,
                height * scale,
            );
            let Some(glass) = frame_glass.draw(&backdrop, shape, material) else {
                return false;
            };

            let bounds = graphene::Rect::new(0.0, 0.0, width, height);
            if let Some((dx, dy, blur, color)) =
                kind.liquid_shadow(light, width, height, crate::liquid_glass::glass_tint())
            {
                let rounded = gsk::RoundedRect::from_rect(bounds, radius);
                snapshot.append_outset_shadow(&rounded, &color, dx, dy, 0.0, blur);
            }
            let rim_width = LIQUID_RIM_PX / display_scale;
            let rim = graphene::Rect::new(
                -rim_width,
                -rim_width,
                width + rim_width * 2.0,
                height + rim_width * 2.0,
            );
            let rim_radius = if radius > 0.0 {
                radius + rim_width
            } else {
                0.0
            };
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(rim, rim_radius));
            snapshot.append_texture(&glass, &region);
            snapshot.pop();
            true
        }
    }

    impl WidgetImpl for GlassFrame {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let width = obj.width() as f32;
            let height = obj.height() as f32;
            if width > 0.0 && height > 0.0 {
                if self.follow_window.get() {
                    if let Some(root) = obj.root() {
                        self.light.set(root.has_css_class("goosic-light"));
                        self.high_contrast
                            .set(root.has_css_class("goosic-high-contrast"));
                    }
                }
                let kind = self.kind.get();
                let light = self.light.get();
                let high_contrast = self.high_contrast.get();
                let bounds = graphene::Rect::new(0.0, 0.0, width, height);
                let radius = kind.corner_radius(width, height);
                let rounded = gsk::RoundedRect::from_rect(bounds, radius);

                if high_contrast {
                    snapshot.push_rounded_clip(&rounded);
                    snapshot.append_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 1.0), &bounds);
                    snapshot.pop();
                    let white = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
                    let widths = match kind {
                        GlassKind::SidePanel => [0.0, 0.0, 0.0, 2.0],
                        _ => [2.0, 2.0, 2.0, 2.0],
                    };
                    snapshot.append_border(&rounded, &widths, &[white, white, white, white]);
                } else if self.snapshot_liquid(snapshot, width, height) {
                    // SparkGlass drew the glass.
                } else {
                    if let Some((dx, dy, blur, color)) = kind.shadow(light) {
                        snapshot.append_outset_shadow(&rounded, &color, dx, dy, 0.0, blur);
                    }
                    snapshot.push_rounded_clip(&rounded);

                    // Opaque base prevents sharp underlying pixels from bleeding through the blur.
                    // Clear glass has no base of its own: only the blurred backdrop shows.
                    let base = kind.base(light);
                    snapshot.append_color(&base, &bounds);

                    let should_blur = blur_enabled() && IN_GLASS_SNAPSHOT.with(|busy| !busy.get());
                    if should_blur {
                        if let Some(underlay) = self.underlay.upgrade() {
                            if let Some(underlay_parent) = underlay.parent() {
                                if let Some(rel) = self.underlay_bounds(&underlay) {
                                    let blur_r = kind.blur_radius()
                                        * crate::liquid_glass::toward_tinted(
                                            crate::liquid_glass::glass_tint(),
                                            CLEAR_BLUR,
                                            1.0,
                                        );
                                    // Clip tightly around this frame (+blur margin) so GSK only
                                    // blurs the slice behind the glass instead of the full window.
                                    let sample_rect = graphene::Rect::new(
                                        -blur_r,
                                        -blur_r,
                                        width + blur_r * 2.0,
                                        height + blur_r * 2.0,
                                    );
                                    IN_GLASS_SNAPSHOT.with(|busy| busy.set(true));
                                    let frost = Frost {
                                        underlay: &underlay,
                                        parent: &underlay_parent,
                                        offset: graphene::Point::new(-rel.x(), -rel.y()),
                                        radius: blur_r,
                                        base,
                                        sample: sample_rect,
                                    };
                                    if !self.append_downscaled_frost(snapshot, &frost) {
                                        frost.append(snapshot);
                                    }
                                    IN_GLASS_SNAPSHOT.with(|busy| busy.set(false));
                                }
                            }
                        }
                    }

                    // Translucent frosted veil, as tinted as the Liquid Glass setting asks.
                    let mut veil = kind.tint(light);
                    veil.set_alpha(
                        veil.alpha()
                            * crate::liquid_glass::toward_tinted(
                                crate::liquid_glass::glass_tint(),
                                CLEAR_VEIL,
                                1.0,
                            ),
                    );
                    snapshot.append_color(&veil, &bounds);

                    // Subtle top-edge luminous sheen for depth without Liquid Glass distortion.
                    let top = kind.specular_top(light);
                    let clear = gdk::RGBA::new(1.0, 1.0, 1.0, 0.0);
                    snapshot.append_linear_gradient(
                        &bounds,
                        &graphene::Point::new(0.0, 0.0),
                        &graphene::Point::new(0.0, height.min(48.0)),
                        &[
                            gsk::ColorStop::new(0.0, top),
                            gsk::ColorStop::new(1.0, clear),
                        ],
                    );

                    snapshot.pop();

                    let (widths, border_color) = kind.border(light);
                    snapshot.append_border(
                        &rounded,
                        &widths,
                        &[border_color, border_color, border_color, border_color],
                    );
                }
            }

            if let Some(child) = self.child.borrow().as_ref() {
                obj.snapshot_child(child, snapshot);
            }
        }
    }
}

glib::wrapper! {
    pub struct GlassFrame(ObjectSubclass<imp::GlassFrame>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GlassFrame {
    pub fn new(kind: GlassKind) -> Self {
        let frame: Self = glib::Object::new();
        frame.imp().kind.set(kind);
        FRAMES.with(|frames| frames.borrow_mut().push(frame.downgrade()));
        frame
    }

    pub fn set_child(&self, child: &impl IsA<gtk::Widget>) {
        if let Some(previous) = self.imp().child.borrow_mut().take() {
            previous.unparent();
        }
        let widget = child.upcast_ref::<gtk::Widget>();
        widget.set_parent(self);
        *self.imp().child.borrow_mut() = Some(widget.clone());
    }

    pub fn set_underlay(&self, underlay: &impl IsA<gtk::Widget>) {
        let widget = underlay.upcast_ref::<gtk::Widget>();
        self.imp().underlay.set(Some(widget));
        self.queue_draw();
    }

    pub fn set_kind(&self, kind: GlassKind) {
        if self.imp().kind.replace(kind) != kind {
            self.queue_draw();
        }
    }

    /// Takes light and high contrast from the window at each draw instead of from a group.
    pub fn follow_window_appearance(&self) {
        self.imp().follow_window.set(true);
        self.queue_draw();
    }

    pub fn set_appearance(&self, light: bool, high_contrast: bool) {
        let imp = self.imp();
        let changed = imp.light.replace(light) != light
            || imp.high_contrast.replace(high_contrast) != high_contrast;
        if changed {
            self.queue_draw();
        }
    }
}

/// Coordinates redraw invalidation and theme updates for a set of frosted-glass frames sharing
/// an underlay scene.
#[derive(Clone, Default)]
pub struct GlassGroup {
    frames: Rc<RefCell<Vec<glib::WeakRef<GlassFrame>>>>,
    light: Rc<Cell<bool>>,
    high_contrast: Rc<Cell<bool>>,
}

impl GlassGroup {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn wrap(
        &self,
        child: &impl IsA<gtk::Widget>,
        kind: GlassKind,
        underlay: Option<&gtk::Widget>,
    ) -> GlassFrame {
        let frame = GlassFrame::new(kind);
        frame.set_child(child);
        if let Some(underlay) = underlay {
            frame.set_underlay(underlay);
        }
        frame.set_appearance(self.light.get(), self.high_contrast.get());
        self.register(&frame);
        frame
    }

    pub fn register(&self, frame: &GlassFrame) {
        frame.set_appearance(self.light.get(), self.high_contrast.get());
        self.frames.borrow_mut().push(frame.downgrade());
    }

    pub fn set_underlay_all(&self, underlay: &impl IsA<gtk::Widget>) {
        let widget = underlay.upcast_ref::<gtk::Widget>();
        self.frames.borrow_mut().retain(|weak| {
            if let Some(frame) = weak.upgrade() {
                frame.set_underlay(widget);
                true
            } else {
                false
            }
        });
    }

    pub fn set_appearance(&self, light: bool, high_contrast: bool) {
        self.light.set(light);
        self.high_contrast.set(high_contrast);
        self.frames.borrow_mut().retain(|weak| {
            if let Some(frame) = weak.upgrade() {
                frame.set_appearance(light, high_contrast);
                true
            } else {
                false
            }
        });
    }

    /// Redraws every frame's blurred underlay, for when what lies behind the glass changed. Without
    /// live blur a frame draws only its own tint, so there is nothing behind it to catch up with
    /// and this does nothing: forcing a redraw of every glass surface on each playback refresh was
    /// most of the software renderer's work.
    pub fn invalidate(&self) {
        if !blur_enabled() {
            return;
        }
        self.frames.borrow_mut().retain(|weak| {
            if let Some(frame) = weak.upgrade() {
                if frame.is_visible() && frame.is_mapped() {
                    frame.queue_draw();
                }
                true
            } else {
                false
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_shadow_follows_sparkglass_size_and_tint() {
        let (dx, dy, blur, color) = GlassKind::Card
            .liquid_shadow(false, 640.0, 498.0, 1.0)
            .unwrap();
        assert_eq!((dx, dy), (0.0, 16.0));
        assert!((blur - 67.0).abs() < 1e-4);
        assert!((color.alpha() - 0.181).abs() < 1e-4);

        let (_, _, blur, color) = GlassKind::PlayerPill
            .liquid_shadow(true, 380.0, 88.0, 1.0)
            .unwrap();
        assert!((blur - 10.6).abs() < 1e-4);
        assert!((color.alpha() - 0.0126).abs() < 1e-4);

        assert!(GlassKind::Card
            .liquid_shadow(false, 640.0, 498.0, 0.0)
            .is_none());
        assert!(GlassKind::Menu
            .liquid_shadow(false, 640.0, 498.0, 1.0)
            .is_none());
        let (dx, dy, _, _) = GlassKind::SidebarOverlay
            .liquid_shadow(true, 260.0, 800.0, 1.0)
            .unwrap();
        assert_eq!((dx, dy), (16.0, 0.0));
    }

    #[test]
    fn frosted_glass_blurs_at_half_density_from_2x() {
        assert_eq!(frost_render_scale(1.0), None);
        assert_eq!(frost_render_scale(1.5), None);
        assert_eq!(frost_render_scale(2.0), Some(1.0));
        assert_eq!(frost_render_scale(3.0), Some(1.5));
    }

    #[test]
    fn hidpi_glass_draws_a_little_below_the_screen() {
        assert_eq!(liquid_render_scale(1.0), 1.0);
        assert_eq!(liquid_render_scale(1.25), 1.25);
        assert_eq!(liquid_render_scale(2.0), 1.5);
        assert_eq!(liquid_render_scale(3.0), 2.25);
    }

    #[test]
    fn only_the_software_renderer_gives_up_live_blur() {
        assert!(!renderer_blurs("GskCairoRenderer"));
        for gpu in ["GskGLRenderer", "GskNglRenderer", "GskVulkanRenderer"] {
            assert!(renderer_blurs(gpu), "{gpu}");
        }
        set_blur_enabled(false);
        assert!(!blur_enabled());
        set_blur_enabled(true);
        assert!(blur_enabled());
    }
}

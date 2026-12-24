//! GOOSIC-SPIKE: draws a macOS GPUI window through `gpui_renderer_wgpu` instead of the Metal
//! renderer in `gpui_platform_apple`.
//!
//! The window code calls the same handful of methods it calls on `MetalRenderer`, so this is an
//! adapter with that shape. It owns the `CAMetalLayer` the view hands to AppKit as its backing
//! layer and gives wgpu that layer as its surface. With it, the renderer that Linux already uses
//! -- and the glass pass added to it -- runs and can be checked on a Mac.

use std::{ffi::c_void, rc::Rc, sync::Arc};

use anyhow::Result;
use gpui::{DevicePixels, Scene, Size};
use gpui_renderer_wgpu::{GpuContext, WgpuAtlas, WgpuRenderer, WgpuSurfaceConfig};
use objc2::rc::Retained;
use objc2_quartz_core::{CAAutoresizingMask, CAMetalLayer};

pub type Context = GpuContext;
pub type Renderer = WgpuMacRenderer;

pub fn new_renderer(context: Context, transparent: bool, _use_display_p3: bool) -> Result<Renderer> {
    WgpuMacRenderer::new(context, transparent)
}

pub struct WgpuMacRenderer {
    layer: Retained<CAMetalLayer>,
    renderer: WgpuRenderer,
    presents_with_transaction: bool,
    /// What lies over native glass, from the lowest layer up.
    glass_layers: Vec<Retained<CAMetalLayer>>,
}

impl WgpuMacRenderer {
    fn new(context: Context, transparent: bool) -> Result<Self> {
        let layer = CAMetalLayer::new();
        layer.setOpaque(!transparent);
        layer.setNeedsDisplayOnBoundsChange(true);
        layer.setAutoresizingMask(
            CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
        );
        let config = WgpuSurfaceConfig {
            size: Size {
                width: DevicePixels(1),
                height: DevicePixels(1),
            },
            transparent,
            preferred_present_mode: None,
        };
        let ptr = Retained::as_ptr(&layer) as *mut c_void;
        // SAFETY: `layer` is retained by `self` for as long as the renderer exists.
        let renderer =
            unsafe { WgpuRenderer::new_from_core_animation_layer(Rc::clone(&context), ptr, config)? };
        Ok(Self {
            layer,
            renderer,
            presents_with_transaction: false,
            glass_layers: Vec::new(),
        })
    }

    pub fn layer(&self) -> Option<&CAMetalLayer> {
        Some(&self.layer)
    }

    pub fn layer_ptr(&self) -> *mut CAMetalLayer {
        Retained::as_ptr(&self.layer).cast_mut()
    }

    pub fn sprite_atlas(&self) -> &Arc<WgpuAtlas> {
        self.renderer.sprite_atlas()
    }

    pub fn presents_with_transaction(&self) -> bool {
        self.presents_with_transaction
    }

    /// wgpu presents on its own schedule; the flag is kept only so the window's live-resize
    /// bookkeeping reads back what it set.
    pub fn set_presents_with_transaction(&mut self, presents_with_transaction: bool) {
        self.presents_with_transaction = presents_with_transaction;
    }

    pub fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        self.renderer.update_drawable_size(size);
    }

    pub fn update_transparency(&mut self, transparent: bool) {
        self.layer.setOpaque(!transparent);
        self.renderer.update_transparency(transparent);
    }

    pub fn destroy(&mut self) {
        self.renderer.destroy();
    }

    pub fn draw(&mut self, scene: &Scene) {
        let layers = scene.glass_layers().iter().copied().max().unwrap_or(0);
        while self.glass_layers.len() < layers {
            let layer = CAMetalLayer::new();
            layer.setContentsScale(self.layer.contentsScale());
            let ptr = Retained::as_ptr(&layer) as *mut c_void;
            // SAFETY: `layer` is retained by `self` for as long as the renderer exists.
            if let Err(error) = unsafe { self.renderer.add_glass_layer(ptr) } {
                log::error!("no layer for native glass: {error:#}");
                gpui::NATIVE_GLASS.store(false, std::sync::atomic::Ordering::Relaxed);
                break;
            }
            self.glass_layers.push(layer);
        }
        self.renderer.draw(scene);
    }

    pub fn glass_layers(&self) -> &[Retained<CAMetalLayer>] {
        &self.glass_layers
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn render_to_image(&mut self, _scene: &Scene) -> Result<image::RgbaImage> {
        anyhow::bail!("render_to_image is not implemented by the spike's wgpu adapter")
    }
}

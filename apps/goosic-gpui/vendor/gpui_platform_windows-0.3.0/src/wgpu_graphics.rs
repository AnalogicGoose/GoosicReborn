//! GOOSIC-SPIKE: draws a Windows GPUI window through `gpui_renderer_wgpu` (Direct3D 12) instead
//! of the Direct3D 11 renderer, so the glass pass added to the wgpu renderer runs on Windows too.
//!
//! It has the same shape as `gpui_renderer_d3d11`'s session and renderer, which is all the window
//! code sees (`graphics.rs`). Two things are simpler than Direct3D 11's: the window keeps its
//! redirection bitmap rather than presenting through DirectComposition, and a lost device is found
//! by the renderer when it next draws, not by the vsync thread's monitor.
//!
//! Not yet built or run on Windows: the machine that wrote it has no Windows target. Gemini's
//! Windows CI is the first check, and a live run on a real machine is the second.

use std::{num::NonZeroIsize, rc::Rc, sync::Arc};

use anyhow::{Context as _, Result};
use gpui::{DevicePixels, GpuSpecs, PlatformAtlas, Scene, Size, WindowBackgroundAppearance};
use gpui_renderer_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle,
    RawWindowHandle, Win32WindowHandle, WindowHandle, WindowsDisplayHandle,
};
use windows::Win32::Foundation::HWND;

/// The GPU context every window shares, created by the first window's renderer.
#[derive(Clone)]
pub(crate) struct GraphicsSession {
    context: GpuContext,
}

impl GraphicsSession {
    pub(crate) fn new(_disable_direct_composition: bool) -> Result<Self> {
        Ok(Self {
            context: Rc::new(std::cell::RefCell::new(None)),
        })
    }

    /// The vsync thread polls this. wgpu reports a lost device to the renderer itself, which
    /// recovers on its next draw, so there is nothing to poll.
    pub(crate) fn device_monitor(
        &self,
        _on_recovered: impl Fn(&Self) + Send + 'static,
    ) -> impl FnMut() -> Result<()> + Send + 'static {
        || Ok(())
    }

    pub(crate) fn uses_direct_composition(&self) -> bool {
        false
    }

    pub(crate) fn create_renderer(
        &self,
        hwnd: HWND,
        _font_params: &crate::direct_write::FontRenderingParams,
    ) -> Result<GraphicsRenderer> {
        let window = Win32Window::new(hwnd)?;
        let config = WgpuSurfaceConfig {
            size: Size {
                width: DevicePixels(1),
                height: DevicePixels(1),
            },
            transparent: false,
            preferred_present_mode: None,
        };
        let renderer = WgpuRenderer::new(Rc::clone(&self.context), &window, config, None)
            .context("creating the wgpu renderer for a window")?;
        Ok(GraphicsRenderer {
            window,
            renderer,
            transparent: false,
        })
    }

    pub(crate) fn recover_renderer(&self, renderer: &mut GraphicsRenderer) -> Result<()> {
        let window = renderer.window.clone();
        renderer.renderer.recover(&window)
    }
}

pub(crate) struct GraphicsRenderer {
    window: Win32Window,
    renderer: WgpuRenderer,
    transparent: bool,
}

impl GraphicsRenderer {
    pub(crate) fn resize(&mut self, size: Size<DevicePixels>) {
        self.renderer.update_drawable_size(size);
    }

    /// Called for a forced frame, which is drawn even if it looks like the last one.
    pub(crate) fn mark_drawable(&mut self) {
        self.renderer.forget_shown();
    }

    pub(crate) fn draw(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<()> {
        let transparent = background_appearance != WindowBackgroundAppearance::Opaque;
        if transparent != self.transparent {
            self.transparent = transparent;
            self.renderer.update_transparency(transparent);
        }
        if self.renderer.device_lost() {
            let window = self.window.clone();
            self.renderer.recover(&window)?;
        }
        self.renderer.draw(scene);
        Ok(())
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn render_to_image(
        &mut self,
        _scene: &Scene,
        _background_appearance: WindowBackgroundAppearance,
    ) -> Result<image::RgbaImage> {
        anyhow::bail!("render_to_image is not implemented by the wgpu adapter")
    }

    pub(crate) fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.renderer.sprite_atlas().clone()
    }

    pub(crate) fn gpu_specs(&self) -> Result<GpuSpecs> {
        self.renderer
            .gpu_specs()
            .context("the wgpu renderer has no adapter")
    }
}

/// A window handle wgpu can make a surface from. The HWND outlives the renderer: the window
/// drops its renderer before the native window is destroyed.
#[derive(Clone, Debug)]
struct Win32Window {
    hwnd: NonZeroIsize,
}

// SAFETY: an HWND is an opaque identifier; wgpu only reads it to create the swapchain.
unsafe impl Send for Win32Window {}
unsafe impl Sync for Win32Window {}

impl Win32Window {
    fn new(hwnd: HWND) -> Result<Self> {
        let hwnd = NonZeroIsize::new(hwnd.0 as isize).context("a window without a handle")?;
        Ok(Self { hwnd })
    }
}

impl HasWindowHandle for Win32Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.hwnd));
        // SAFETY: the HWND is valid while the window, which owns this renderer, exists.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Win32Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let raw = RawDisplayHandle::Windows(WindowsDisplayHandle::new());
        // SAFETY: the Windows display handle carries no data.
        Ok(unsafe { DisplayHandle::borrow_raw(raw) })
    }
}

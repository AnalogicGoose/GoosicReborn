//! GOOSIC-SPIKE: draws a Windows GPUI window through `gpui_renderer_wgpu` (Direct3D 12) instead
//! of the Direct3D 11 renderer, so the glass pass added to the wgpu renderer runs on Windows too.
//!
//! It has the same shape as `gpui_renderer_d3d11`'s session and renderer, which is all the window
//! code sees (`graphics.rs`). Two things are simpler than Direct3D 11's: only a window that opens
//! see-through presents through DirectComposition, the others keep their redirection bitmap, and a
//! lost device is found by the renderer when it next draws, not by the vsync thread's monitor.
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
use windows::Win32::{
    Foundation::HWND,
    Graphics::DirectComposition::{
        DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionTarget,
        IDCompositionVisual2,
    },
};
use windows::core::Interface;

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
        transparent: bool,
    ) -> Result<GraphicsRenderer> {
        let window = Win32Window::new(hwnd)?;
        let composition = transparent.then(|| Composition::new(hwnd)).transpose()?;
        let config = WgpuSurfaceConfig {
            size: Size {
                width: DevicePixels(1),
                height: DevicePixels(1),
            },
            transparent,
            preferred_present_mode: None,
            composition_visual: composition.as_ref().map(Composition::visual),
        };
        let renderer = WgpuRenderer::new(Rc::clone(&self.context), &window, config, None)
            .context("creating the wgpu renderer for a window")?;
        Ok(GraphicsRenderer {
            window,
            renderer,
            transparent,
            composition,
        })
    }

    pub(crate) fn recover_renderer(&self, renderer: &mut GraphicsRenderer) -> Result<()> {
        let window = renderer.window.clone();
        renderer.renderer.recover(&window)?;
        renderer.commit()
    }
}

pub(crate) struct GraphicsRenderer {
    window: Win32Window,
    renderer: WgpuRenderer,
    transparent: bool,
    /// Only for a window that opened see-through. Dropped after the renderer that draws on it.
    composition: Option<Composition>,
}

impl GraphicsRenderer {
    pub(crate) fn resize(&mut self, size: Size<DevicePixels>) {
        self.renderer.update_drawable_size(size);
    }

    /// Called for a forced frame, which is drawn even if it looks like the last one.
    pub(crate) fn mark_drawable(&mut self) {
        self.renderer.forget_shown();
    }

    /// Whether the other windows must be told to let go of the lost device too.
    pub(crate) fn is_first_to_find_loss(&self) -> bool {
        self.renderer.is_first_to_find_loss()
    }

    /// Whether there is still no device to draw with, so that building a scene is pointless.
    pub(crate) fn device_lost(&self) -> bool {
        self.renderer.device_lost()
    }

    /// Rebuilds the renderer when its device is lost. Returns whether it was lost, in which case
    /// the scene at hand must not be drawn: its pictures went with the device, or the driver is
    /// not back yet. The next frame has to be a forced one, which tries again if need be.
    pub(crate) fn recover_if_lost(&mut self) -> bool {
        if !self.renderer.device_lost() {
            return false;
        }
        if let Some(composition) = &mut self.composition {
            if let Err(err) = composition.release_content() {
                log::warn!("the lost swapchain could not be let go: {err:#}");
            }
        }
        let window = self.window.clone();
        if let Err(err) = self.renderer.recover(&window) {
            log::warn!("GPU recovery failed, will retry on next frame: {err:#}");
        }
        true
    }

    pub(crate) fn draw(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<()> {
        let transparent = background_appearance != WindowBackgroundAppearance::Opaque;
        // A composed window stays one: its swapchain cannot change how it is mixed, and a solid
        // page covers it all the same.
        if self.composition.is_none() && transparent != self.transparent {
            self.transparent = transparent;
            self.renderer.update_transparency(transparent);
        }
        self.renderer.draw(scene);
        self.commit()
    }

    /// Shows what the visual was last given. The swapchain presents by itself after that.
    fn commit(&mut self) -> Result<()> {
        match &mut self.composition {
            Some(composition) => composition.commit(),
            None => Ok(()),
        }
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

/// The DirectComposition tree of a see-through window: one visual over all of it, whose content is
/// the renderer's swapchain. A swapchain made for the window itself is always opaque.
struct Composition {
    device: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual2,
}

impl Composition {
    fn new(hwnd: HWND) -> Result<Self> {
        // SAFETY: plain COM calls on objects made here, for a window that is being created.
        unsafe {
            let device: IDCompositionDesktopDevice =
                DCompositionCreateDevice2(None).context("creating a DirectComposition device")?;
            let target = device
                .CreateTargetForHwnd(hwnd, false)
                .context("creating a DirectComposition target")?;
            let visual = device
                .CreateVisual()
                .context("creating a DirectComposition visual")?;
            target
                .SetRoot(&visual)
                .context("setting the DirectComposition root")?;
            Ok(Self {
                device,
                _target: target,
                visual,
            })
        }
    }

    fn visual(&self) -> std::ptr::NonNull<std::ffi::c_void> {
        std::ptr::NonNull::new(self.visual.as_raw()).expect("a COM object is never null")
    }

    /// Lets go of the swapchain, which would keep a lost device alive.
    fn release_content(&mut self) -> Result<()> {
        // SAFETY: the visual lives as long as `self`; no content is always allowed.
        unsafe { self.visual.SetContent(None) }.context("clearing the DirectComposition visual")?;
        self.commit()
    }

    /// wgpu gives the visual a new swapchain when the surface is first configured and after a lost
    /// device, and leaves the commit to us. One with nothing to commit costs next to nothing.
    fn commit(&mut self) -> Result<()> {
        // SAFETY: the device lives as long as `self`.
        unsafe { self.device.Commit() }.context("committing the DirectComposition tree")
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

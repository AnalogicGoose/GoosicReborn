//! Takes the graphics device away from a running renderer on Windows, as a driver reset does, and
//! checks that rebuilding it ends in an answer rather than a panic (issue #615).
//!
//! CI has no graphics card, so this draws on Direct3D's software adapter. `WgpuRenderer::recover`
//! turns that adapter down on purpose, because after a real reset the card needs a moment to come
//! back; the second half therefore builds the context itself, on the instance `recover` uses.
//! What it cannot show is a driver whose OpenGL is broken, which is what made `glow` panic.
#![cfg(windows)]

use std::{cell::RefCell, num::NonZeroIsize, rc::Rc};

use gpui::{DevicePixels, Scene, Size};
use gpui_renderer_wgpu::{
    wgpu, GpuContext, WgpuBackend, WgpuContext, WgpuRenderer, WgpuSurfaceConfig,
};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use windows::{
    core::{w, Interface},
    Win32::{
        Foundation::HWND,
        Graphics::Direct3D12::ID3D12Device5,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
        },
    },
};

#[derive(Clone, Debug)]
struct TestWindow(NonZeroIsize);

impl HasWindowHandle for TestWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the test destroys the window after everything that draws on it is gone.
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(self.0)))
        })
    }
}

impl HasDisplayHandle for TestWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

fn config() -> WgpuSurfaceConfig {
    WgpuSurfaceConfig {
        size: Size {
            width: DevicePixels(64),
            height: DevicePixels(64),
        },
        transparent: false,
        preferred_present_mode: None,
        composition_visual: None,
    }
}

fn a_window() -> (HWND, TestWindow) {
    // SAFETY: a plain window of a system class, used and destroyed on the test's thread.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Goosic device loss test"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            64,
            64,
            None,
            None,
            None,
            None,
        )
    }
    .expect("a window");
    let window = TestWindow(NonZeroIsize::new(hwnd.0 as isize).expect("a window handle"));
    (hwnd, window)
}

#[test]
fn a_removed_device_is_rebuilt_without_a_panic() {
    let (hwnd, window) = a_window();
    let (other_hwnd, other_window) = a_window();

    let context: GpuContext = Rc::new(RefCell::new(None));
    let mut renderer = WgpuRenderer::new(Rc::clone(&context), &window, config(), None)
        .expect("a renderer on whatever adapter this machine has");
    renderer.draw(&Scene::default());
    let mut other = WgpuRenderer::new(Rc::clone(&context), &other_window, config(), None)
        .expect("a second window on the same device, as the mini player is");
    other.draw(&Scene::default());
    assert!(!renderer.device_lost());

    {
        let context = context.borrow();
        let device = &context.as_ref().expect("a context").device;
        // SAFETY: removing the device is what this test is about; wgpu keeps owning it.
        unsafe {
            device
                .as_hal::<wgpu::hal::api::Dx12>()
                .expect("Direct3D 12, which Goosic prefers on Windows")
                .raw_device()
                .cast::<ID3D12Device5>()
                .expect("ID3D12Device5")
                .RemoveDevice();
        }
    }

    // The loss is reported by the next work that reaches the device, as it was to the listener's
    // window. A picture that has not changed is not drawn again, so what was shown is forgotten.
    for _ in 0..5 {
        if renderer.device_lost() {
            break;
        }
        renderer.forget_shown();
        renderer.draw(&Scene::default());
        if let Some(context) = context.borrow().as_ref() {
            println!("polled: {:?}", context.device.poll(wgpu::PollType::Poll));
        }
    }
    assert!(
        renderer.device_lost(),
        "the renderer saw that the device is gone"
    );

    // With a graphics card this succeeds, at the latest once both windows have let go of the lost
    // device; without one it says so, and the windows try again.
    assert!(renderer.is_first_to_find_loss());
    for (renderer, window) in [(&mut renderer, &window), (&mut other, &other_window)] {
        match renderer.recover(window) {
            Ok(()) => assert!(!renderer.device_lost()),
            Err(error) => println!("no card to recover on: {error:#}"),
        }
        assert!(!renderer.is_first_to_find_loss());
        // A second try must know this too: only a window that drew with OpenGL may return to it.
        assert_eq!(renderer.backend(), WgpuBackend::Native(wgpu::Backend::Dx12));
    }

    if context.borrow().is_none() {
        let instance = WgpuContext::recovery_instance(Some(Box::new(window.clone())), None);
        // SAFETY: as in `TestWindow`.
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: None,
                raw_window_handle: window.window_handle().unwrap().as_raw(),
            })
        }
        .expect("a surface on the same window");
        let rebuilt = WgpuContext::new(instance, &surface, &config(), None)
            .expect("the same window can be drawn on again");
        assert!(!rebuilt.device_lost());
    }

    drop(renderer);
    drop(other);
    drop(context);
    for hwnd in [hwnd, other_hwnd] {
        // SAFETY: made above, on this thread.
        unsafe { DestroyWindow(hwnd) }.expect("the window is closed");
    }
}

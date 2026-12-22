//! What the system asks of every app: less motion, no transparency, more contrast. Goosic's own
//! switches can only ask for more of the same.
//!
//! It is read again whenever a window comes forward, which is how a listener returns from the
//! system's settings. The Mac also says when it changes, and Windows is asked every few seconds.

use gpui::{App, Global};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct System {
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
    pub increase_contrast: bool,
}

impl Global for System {}

impl System {
    pub fn get(cx: &App) -> Self {
        cx.try_global().copied().unwrap_or_default()
    }

    fn take(self, cx: &mut App) {
        if self != Self::get(cx) {
            cx.set_global(self);
        }
    }
}

/// Takes up what the system asks before the first window is drawn, and follows it from then on.
/// Linux answers through another program, so there the first window does not wait.
pub fn start(cx: &mut App) {
    cx.set_global(System::default());
    #[cfg(any(windows, target_os = "macos"))]
    read().take(cx);
    #[cfg(not(any(windows, target_os = "macos")))]
    again(cx);
    #[cfg(target_os = "macos")]
    {
        use futures::StreamExt;
        let mut told = crate::mac::watch_accessibility();
        cx.spawn(async move |cx| {
            while told.next().await.is_some() {
                cx.update(|cx| read().take(cx));
            }
        })
        .detach();
    }
    #[cfg(windows)]
    cx.spawn(async move |cx| loop {
        let wait = std::time::Duration::from_secs(3);
        cx.background_executor().timer(wait).await;
        cx.update(|cx| read().take(cx));
    })
    .detach();
}

/// Reads it again.
pub fn again(cx: &mut App) {
    let read = cx.background_executor().spawn(async { read() });
    cx.spawn(async move |cx| {
        let system = read.await;
        cx.update(|cx| system.take(cx));
    })
    .detach();
}

#[cfg(target_os = "macos")]
fn read() -> System {
    crate::mac::accessibility()
}

#[cfg(windows)]
fn read() -> System {
    use std::ffi::c_void;

    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, out: *mut c_void, update: u32) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }
    const GET_CLIENT_AREA_ANIMATION: u32 = 0x1042;
    const GET_HIGH_CONTRAST: u32 = 0x0042;
    const HIGH_CONTRAST_ON: u32 = 1;
    const CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const DWORD_ONLY: u32 = 0x10;

    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // What cannot be read asks for nothing.
    let mut animates = 1_i32;
    let mut contrast = HighContrast {
        size: std::mem::size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: std::ptr::null_mut(),
    };
    let mut transparent = 1_u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = wide("EnableTransparency");
    // SAFETY: each call writes no more than the variable it is given holds, as `size` says, and
    // both strings end in a zero and outlive the call.
    let (told_motion, told_contrast, told_transparency) = unsafe {
        (
            SystemParametersInfoW(
                GET_CLIENT_AREA_ANIMATION,
                0,
                (&mut animates as *mut i32).cast(),
                0,
            ) != 0,
            SystemParametersInfoW(
                GET_HIGH_CONTRAST,
                contrast.size,
                (&mut contrast as *mut HighContrast).cast(),
                0,
            ) != 0,
            RegGetValueW(
                CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                DWORD_ONLY,
                std::ptr::null_mut(),
                (&mut transparent as *mut u32).cast(),
                &mut size,
            ) == 0,
        )
    };
    System {
        reduce_motion: told_motion && animates == 0,
        reduce_transparency: told_transparency && transparent == 0,
        increase_contrast: told_contrast && contrast.flags & HIGH_CONTRAST_ON != 0,
    }
}

/// The desktop's settings portal, which GNOME, KDE and others answer. No desktop has a setting for
/// transparency there.
#[cfg(not(any(windows, target_os = "macos")))]
fn read() -> System {
    let ask = |namespace: &str, key: &str| -> Option<String> {
        let output = std::process::Command::new("gdbus")
            .args(["call", "--session", "--timeout", "2"])
            .args(["--dest", "org.freedesktop.portal.Desktop"])
            .args(["--object-path", "/org/freedesktop/portal/desktop"])
            .args(["--method", "org.freedesktop.portal.Settings.Read"])
            .args([namespace, key])
            // The program is the system's, so it must not load what the AppImage carries.
            .env_remove("LD_LIBRARY_PATH")
            .output()
            .ok()?;
        let answered = output.status.success();
        answered.then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    let is = |namespace, key, wanted| ask(namespace, key).is_some_and(|text| says(&text, wanted));
    System {
        reduce_motion: is("org.gnome.desktop.interface", "enable-animations", "false")
            || is("org.freedesktop.appearance", "reduced-motion", "uint32 1"),
        reduce_transparency: false,
        increase_contrast: is("org.freedesktop.appearance", "contrast", "uint32 1")
            || is("org.gnome.desktop.a11y.interface", "high-contrast", "true"),
    }
}

/// Whether `gdbus` printed this value, which arrives wrapped in variants: `(<<uint32 1>>,)`.
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
fn says(printed: &str, wanted: &str) -> bool {
    let wrapping = ['(', ')', '<', '>', ',', ' ', '\n'];
    printed.trim_matches(wrapping) == wanted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portal_value_is_read_through_its_wrapping() {
        assert!(says("(<<false>>,)\n", "false"));
        assert!(says("(<<uint32 1>>,)\n", "uint32 1"));
        assert!(!says("(<<true>>,)\n", "false"));
        assert!(!says("(<<uint32 10>>,)\n", "uint32 1"));
        assert!(!says("", "false"));
    }

    /// This computer answers without failing, whatever it is set to.
    #[test]
    fn the_system_can_be_asked() {
        assert_eq!(read(), read());
    }
}

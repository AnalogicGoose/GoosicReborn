//! System tray icon for Windows and Linux, keeping Goosic reachable when the main window is
//! closed.
//!
//! Like MPRIS and macOS Now Playing, the tray decides nothing: what it shows and which commands it
//! enables come from `goosic_shell_support::media::CommandAvailability`, and every click is
//! rechecked against the player's current state on the main thread before acting.

use std::sync::{Arc, Mutex};

use futures::channel::mpsc::UnboundedSender;
use goosic_protocol::Owner;
use goosic_shell_support::catalog::Track;
use goosic_shell_support::media::{CommandAvailability, MediaSnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    TogglePause,
    Next,
    Previous,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub tooltip: String,
    pub playing: bool,
    pub can_toggle: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            tooltip: "Goosic".into(),
            playing: false,
            can_toggle: false,
            can_next: false,
            can_previous: false,
        }
    }
}

impl Shown {
    pub fn from_snapshot(snapshot: &MediaSnapshot, can_start_restored: bool) -> Self {
        let allowed = CommandAvailability::from_snapshot(snapshot);
        let playing =
            snapshot.track.is_some() && !snapshot.is_paused && snapshot.owner != Owner::None;
        Self {
            tooltip: format_tooltip(snapshot.track.as_ref()),
            playing,
            can_toggle: allowed.toggle_play_pause || can_start_restored,
            can_next: allowed.next,
            can_previous: allowed.previous,
        }
    }
}

pub fn format_tooltip(track: Option<&Track>) -> String {
    let Some(track) = track else {
        return "Goosic".into();
    };
    let detail = if !track.artist.is_empty() {
        track.artist.as_str()
    } else {
        track.subtitle.as_str()
    };
    if detail.is_empty() {
        track.title.clone()
    } else {
        format!("{} — {detail}", track.title)
    }
}

/// Truncates `text` to at most `max_units` UTF-16 code units (appending `'…'` when truncated) and
/// appends a trailing NUL so it fits in a fixed Win32 `WCHAR` buffer without splitting surrogates.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn truncate_utf16(text: &str, max_units: usize) -> Vec<u16> {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= max_units {
        let mut out = units;
        out.push(0);
        return out;
    }
    if max_units == 0 {
        return vec![0];
    }
    let mut keep = max_units - 1;
    // Never leave an unpaired high surrogate before the ellipsis.
    if keep > 0 && (0xD800..=0xDBFF).contains(&units[keep - 1]) {
        keep -= 1;
    }
    let mut out = units[..keep].to_vec();
    out.push('…' as u16);
    out.push(0);
    out
}

#[cfg(windows)]
pub struct Tray {
    hwnd: isize,
    state: Arc<Mutex<Shown>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl Tray {
    pub fn start(events: UnboundedSender<TrayEvent>, initial: Shown) -> Option<Self> {
        win::start(events, initial)
    }

    pub fn update(&self, next: Shown) {
        let changed = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if *guard == next {
                false
            } else {
                *guard = next;
                true
            }
        };
        if changed {
            win::post_update(self.hwnd);
        }
    }
}

#[cfg(windows)]
impl Drop for Tray {
    fn drop(&mut self) {
        win::post_close(self.hwnd);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Mutex};

    use futures::channel::mpsc::UnboundedSender;

    use super::{truncate_utf16, Shown, Tray, TrayEvent};

    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_NULL: u32 = 0x0000;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const WM_APP_TRAY: u32 = 0x8001;
    const WM_APP_UPDATE: u32 = 0x8002;

    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;

    const NIM_ADD: u32 = 0;
    const NIM_MODIFY: u32 = 1;
    const NIM_DELETE: u32 = 2;
    const NIF_MESSAGE: u32 = 1;
    const NIF_ICON: u32 = 2;
    const NIF_TIP: u32 = 4;

    const MF_STRING: u32 = 0x0000;
    const MF_GRAYED: u32 = 0x0001;
    const MF_SEPARATOR: u32 = 0x0800;

    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_BOTTOMALIGN: u32 = 0x0020;
    const TPM_RETURNCMD: u32 = 0x0100;

    const IDI_APPLICATION: usize = 32512;
    const GWLP_USERDATA: i32 = -21;

    const CMD_OPEN: usize = 1;
    const CMD_PLAY_PAUSE: usize = 2;
    const CMD_NEXT: usize = 3;
    const CMD_PREVIOUS: usize = 4;
    const CMD_QUIT: usize = 5;

    static CLASS_SEQ: AtomicUsize = AtomicUsize::new(1);

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: isize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct NotifyIconDataW {
        cb_size: u32,
        h_wnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: Guid,
        h_balloon_icon: isize,
    }

    impl Default for NotifyIconDataW {
        fn default() -> Self {
            // SAFETY: all-zero is a valid initial state for `NOTIFYICONDATAW`.
            unsafe { std::mem::zeroed() }
        }
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn UnregisterClassW(lp_class_name: *const u16, h_instance: isize) -> i32;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: isize,
            h_menu: isize,
            h_instance: isize,
            lp_param: *mut c_void,
        ) -> isize;
        fn DestroyWindow(h_wnd: isize) -> i32;
        fn DefWindowProcW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn RegisterWindowMessageW(lp_string: *const u16) -> u32;
        fn LoadIconW(h_instance: isize, lp_icon_name: *const u16) -> isize;
        fn DestroyIcon(h_icon: isize) -> i32;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(
            h_menu: isize,
            u_flags: u32,
            u_id_new_item: usize,
            lp_new_item: *const u16,
        ) -> i32;
        fn DestroyMenu(h_menu: isize) -> i32;
        fn TrackPopupMenu(
            h_menu: isize,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: isize,
            prc_rect: *const c_void,
        ) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn PostMessageW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn GetMessageW(
            lp_msg: *mut Msg,
            h_wnd: isize,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostQuitMessage(n_exit_code: i32);
        fn GetWindowLongPtrW(h_wnd: isize, n_index: i32) -> isize;
        fn SetWindowLongPtrW(h_wnd: isize, n_index: i32, dw_new_long: isize) -> isize;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NotifyIconDataW) -> i32;
        fn ExtractIconW(h_inst: isize, psz_exe_file_name: *const u16, n_icon_index: u32) -> isize;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
    }

    struct WindowContext {
        events: UnboundedSender<TrayEvent>,
        state: Arc<Mutex<Shown>>,
        h_icon: isize,
        owns_icon: bool,
        taskbar_created: u32,
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn notify(hwnd: isize, icon: isize, tooltip: &str, message: u32) -> bool {
        let mut data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            h_wnd: hwnd,
            u_id: 1,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_APP_TRAY,
            h_icon: icon,
            ..Default::default()
        };
        let tip = truncate_utf16(tooltip, data.sz_tip.len() - 1);
        data.sz_tip[..tip.len()].copy_from_slice(&tip);
        unsafe { Shell_NotifyIconW(message, &mut data) != 0 }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: isize,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowContext;
        if ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) };
        }
        let ctx = unsafe { &*ptr };

        if msg == WM_APP_TRAY {
            let event = (l_param as u32) & 0xFFFF;
            if event == WM_LBUTTONUP {
                let _ = ctx.events.unbounded_send(TrayEvent::Open);
            } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                show_menu(hwnd, ctx);
            }
            return 0;
        }
        if msg == WM_APP_UPDATE {
            let tip = ctx
                .state
                .lock()
                .map(|s| s.tooltip.clone())
                .unwrap_or_else(|_| "Goosic".into());
            notify(hwnd, ctx.h_icon, &tip, NIM_MODIFY);
            return 0;
        }
        if ctx.taskbar_created != 0 && msg == ctx.taskbar_created {
            let tip = ctx
                .state
                .lock()
                .map(|s| s.tooltip.clone())
                .unwrap_or_else(|_| "Goosic".into());
            notify(hwnd, ctx.h_icon, &tip, NIM_ADD);
            return 0;
        }
        if msg == WM_CLOSE {
            notify(hwnd, ctx.h_icon, "", NIM_DELETE);
            unsafe { DestroyWindow(hwnd) };
            return 0;
        }
        if msg == WM_DESTROY {
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) }
    }

    fn show_menu(hwnd: isize, ctx: &WindowContext) {
        let shown = ctx.state.lock().map(|s| s.clone()).unwrap_or_default();
        let menu = unsafe { CreatePopupMenu() };
        if menu == 0 {
            return;
        }
        let append = |flags: u32, id: usize, label: &str| {
            let label = wide(label);
            unsafe { AppendMenuW(menu, flags, id, label.as_ptr()) };
        };
        let sep = || unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, null()) };
        let flag = |enabled: bool| {
            if enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            }
        };

        append(MF_STRING, CMD_OPEN, "Open Goosic");
        sep();
        append(
            flag(shown.can_toggle),
            CMD_PLAY_PAUSE,
            if shown.playing { "Pause" } else { "Play" },
        );
        append(flag(shown.can_next), CMD_NEXT, "Next");
        append(flag(shown.can_previous), CMD_PREVIOUS, "Previous");
        sep();
        append(MF_STRING, CMD_QUIT, "Quit Goosic");

        let mut pt = Point::default();
        unsafe {
            SetForegroundWindow(hwnd);
            GetCursorPos(&mut pt);
        }
        let chosen = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                null(),
            )
        };
        unsafe {
            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }
        let event = match chosen as usize {
            CMD_OPEN => TrayEvent::Open,
            CMD_PLAY_PAUSE => TrayEvent::TogglePause,
            CMD_NEXT => TrayEvent::Next,
            CMD_PREVIOUS => TrayEvent::Previous,
            CMD_QUIT => TrayEvent::Quit,
            _ => return,
        };
        let _ = ctx.events.unbounded_send(event);
    }

    pub fn post_update(hwnd: isize) {
        unsafe {
            PostMessageW(hwnd, WM_APP_UPDATE, 0, 0);
        }
    }

    pub fn post_close(hwnd: isize) {
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }

    pub fn start(events: UnboundedSender<TrayEvent>, initial: Shown) -> Option<Tray> {
        let state = Arc::new(Mutex::new(initial));
        let shared = Arc::clone(&state);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<isize>>(1);

        let thread = std::thread::Builder::new()
            .name("goosic-tray".into())
            .spawn(move || {
                let instance = unsafe { GetModuleHandleW(null()) };
                let seq = CLASS_SEQ.fetch_add(1, Ordering::Relaxed);
                let class_name = wide(&format!("GoosicTray{}-{seq}", std::process::id()));
                let wc = WndClassExW {
                    cb_size: std::mem::size_of::<WndClassExW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: instance,
                    h_icon: 0,
                    h_cursor: 0,
                    hbr_background: 0,
                    lpsz_menu_name: null(),
                    lpsz_class_name: class_name.as_ptr(),
                    h_icon_sm: 0,
                };
                if unsafe { RegisterClassExW(&wc) } == 0 {
                    log::warn!("tray window class registration failed");
                    let _ = ready_tx.send(None);
                    return;
                }
                let empty = wide("");
                // Top-level WS_EX_TOOLWINDOW (not HWND_MESSAGE) so TaskbarCreated broadcasts arrive.
                let hwnd = unsafe {
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW,
                        class_name.as_ptr(),
                        empty.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        instance,
                        null_mut(),
                    )
                };
                if hwnd == 0 {
                    log::warn!("tray window creation failed");
                    unsafe { UnregisterClassW(class_name.as_ptr(), instance) };
                    let _ = ready_tx.send(None);
                    return;
                }

                let exe = std::env::current_exe().ok();
                let extracted = exe
                    .and_then(|p| p.to_str().map(wide))
                    .map(|p| unsafe { ExtractIconW(instance, p.as_ptr(), 0) })
                    .unwrap_or(0);
                let (h_icon, owns_icon) = if extracted != 0 && extracted != 1 {
                    (extracted, true)
                } else {
                    (
                        unsafe { LoadIconW(0, IDI_APPLICATION as *const u16) },
                        false,
                    )
                };

                let taskbar_msg = wide("TaskbarCreated");
                let taskbar_created = unsafe { RegisterWindowMessageW(taskbar_msg.as_ptr()) };

                let ctx = Box::new(WindowContext {
                    events,
                    state: Arc::clone(&shared),
                    h_icon,
                    owns_icon,
                    taskbar_created,
                });
                let ctx_ptr = Box::into_raw(ctx);
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize) };

                let tip = shared
                    .lock()
                    .map(|s| s.tooltip.clone())
                    .unwrap_or_else(|_| "Goosic".into());
                if !notify(hwnd, h_icon, &tip, NIM_ADD) {
                    log::warn!("tray icon registration failed");
                    unsafe {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        let ctx = Box::from_raw(ctx_ptr);
                        if ctx.owns_icon {
                            DestroyIcon(ctx.h_icon);
                        }
                        DestroyWindow(hwnd);
                        UnregisterClassW(class_name.as_ptr(), instance);
                    }
                    let _ = ready_tx.send(None);
                    return;
                }

                let _ = ready_tx.send(Some(hwnd));

                let mut msg = Msg {
                    hwnd: 0,
                    message: 0,
                    w_param: 0,
                    l_param: 0,
                    time: 0,
                    pt: Point::default(),
                };
                while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
                    unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let ctx = Box::from_raw(ctx_ptr);
                    if ctx.owns_icon {
                        DestroyIcon(ctx.h_icon);
                    }
                    UnregisterClassW(class_name.as_ptr(), instance);
                }
            })
            .ok()?;

        match ready_rx.recv().ok().flatten() {
            Some(hwnd) => Some(Tray {
                hwnd,
                state,
                thread: Some(thread),
            }),
            None => {
                let _ = thread.join();
                None
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub struct Tray {
    state: Arc<Mutex<Shown>>,
    revision: Arc<std::sync::atomic::AtomicU32>,
    connection: zbus::blocking::Connection,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl Tray {
    pub fn start(events: UnboundedSender<TrayEvent>, initial: Shown) -> Option<Self> {
        linux::start(events, initial)
    }

    pub fn update(&self, next: Shown) {
        let changed = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if *guard == next {
                false
            } else {
                *guard = next;
                true
            }
        };
        if changed {
            let rev = self
                .revision
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                + 1;
            linux::emit_layout_updated(&self.connection, rev);
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Tray {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
mod registration;

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use futures::channel::mpsc::UnboundedSender;
    use zbus::blocking::{connection::Builder, Connection};
    use zbus::interface;
    use zbus::object_server::SignalEmitter;
    use zbus::zvariant::{ObjectPath, OwnedValue, Value};

    use super::{Shown, Tray, TrayEvent};

    const ITEM_PATH: &str = "/StatusNotifierItem";
    const MENU_PATH: &str = "/MenuBar";
    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    const ICON_PNG: &[u8] =
        include_bytes!("../../../goosic-windows/Goosic.Windows/Assets/Goosic.png");

    /// Decodes the embedded PNG icon into ARGB32 network-byte-order pixmaps for StatusNotifierItem.
    pub(super) fn build_icon_pixmaps() -> Vec<(i32, i32, Vec<u8>)> {
        let Ok(decoded) = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        else {
            return Vec::new();
        };
        let rgba = decoded.into_rgba8();
        [32u32, 64u32]
            .into_iter()
            .map(|size| {
                let resized = image::imageops::resize(
                    &rgba,
                    size,
                    size,
                    image::imageops::FilterType::Lanczos3,
                );
                let mut argb = Vec::with_capacity((size * size * 4) as usize);
                for px in resized.pixels() {
                    let [r, g, b, a] = px.0;
                    argb.extend_from_slice(&[a, r, g, b]);
                }
                (size as i32, size as i32, argb)
            })
            .collect()
    }

    struct StatusNotifierItem {
        events: UnboundedSender<TrayEvent>,
        state: Arc<Mutex<Shown>>,
        icon_pixmap: Vec<(i32, i32, Vec<u8>)>,
    }

    #[interface(name = "org.kde.StatusNotifierItem")]
    impl StatusNotifierItem {
        fn activate(&self, _x: i32, _y: i32) {
            let _ = self.events.unbounded_send(TrayEvent::Open);
        }

        fn secondary_activate(&self, _x: i32, _y: i32) {
            let _ = self.events.unbounded_send(TrayEvent::TogglePause);
        }

        #[zbus(signal)]
        async fn new_title(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

        #[zbus(property)]
        fn category(&self) -> &'static str {
            "ApplicationStatus"
        }

        #[zbus(property)]
        fn id(&self) -> &'static str {
            "io.github.analogicgoose.Goosic"
        }

        #[zbus(property)]
        fn title(&self) -> String {
            self.state
                .lock()
                .map(|s| s.tooltip.clone())
                .unwrap_or_else(|_| "Goosic".into())
        }

        #[zbus(property)]
        fn status(&self) -> &'static str {
            "Active"
        }

        #[zbus(property)]
        fn window_id(&self) -> i32 {
            0
        }

        #[zbus(property)]
        fn icon_theme_path(&self) -> &'static str {
            ""
        }

        #[zbus(property)]
        fn icon_name(&self) -> &'static str {
            if self.icon_pixmap.is_empty() {
                "io.github.analogicgoose.Goosic"
            } else {
                ""
            }
        }

        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            self.icon_pixmap.clone()
        }

        #[zbus(property)]
        fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
            let subtitle = self
                .state
                .lock()
                .map(|s| s.tooltip.clone())
                .unwrap_or_else(|_| "Goosic".into());
            ("".into(), Vec::new(), "Goosic".into(), subtitle)
        }

        #[zbus(property)]
        fn item_is_menu(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn menu(&self) -> ObjectPath<'static> {
            ObjectPath::from_static_str(MENU_PATH).expect("valid menu object path")
        }
    }

    type MenuProps = HashMap<String, OwnedValue>;
    type MenuNode = (i32, MenuProps, Vec<OwnedValue>);

    struct DbusMenu {
        events: UnboundedSender<TrayEvent>,
        state: Arc<Mutex<Shown>>,
        revision: Arc<AtomicU32>,
    }

    impl DbusMenu {
        fn props_for(id: i32, shown: &Shown) -> MenuProps {
            let mut props = HashMap::new();
            let insert_str = |props: &mut MenuProps, k: &str, v: &str| {
                if let Ok(val) = OwnedValue::try_from(Value::from(v)) {
                    props.insert(k.to_owned(), val);
                }
            };
            let insert_bool = |props: &mut MenuProps, k: &str, v: bool| {
                props.insert(k.to_owned(), OwnedValue::from(v));
            };
            match id {
                0 => {
                    insert_str(&mut props, "children-display", "submenu");
                }
                1 => {
                    insert_str(&mut props, "label", "Open Goosic");
                    insert_bool(&mut props, "enabled", true);
                }
                2 => {
                    insert_str(
                        &mut props,
                        "label",
                        if shown.playing { "Pause" } else { "Play" },
                    );
                    insert_bool(&mut props, "enabled", shown.can_toggle);
                }
                3 => {
                    insert_str(&mut props, "label", "Next");
                    insert_bool(&mut props, "enabled", shown.can_next);
                }
                4 => {
                    insert_str(&mut props, "label", "Previous");
                    insert_bool(&mut props, "enabled", shown.can_previous);
                }
                5 => {
                    insert_str(&mut props, "type", "separator");
                }
                6 => {
                    insert_str(&mut props, "label", "Quit Goosic");
                    insert_bool(&mut props, "enabled", true);
                }
                _ => {}
            }
            props
        }

        fn node_for(id: i32, shown: &Shown, depth: i32) -> MenuNode {
            let children = if id == 0 && depth != 0 {
                (1..=6)
                    .filter_map(|child_id| {
                        let node = Self::node_for(child_id, shown, 0);
                        OwnedValue::try_from(Value::from(node)).ok()
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (id, Self::props_for(id, shown), children)
        }
    }

    #[interface(name = "com.canonical.dbusmenu")]
    impl DbusMenu {
        fn get_layout(
            &self,
            parent_id: i32,
            recursion_depth: i32,
            _property_names: Vec<String>,
        ) -> (u32, MenuNode) {
            let rev = self.revision.load(Ordering::Relaxed);
            let shown = self.state.lock().map(|s| s.clone()).unwrap_or_default();
            (rev, Self::node_for(parent_id, &shown, recursion_depth))
        }

        fn get_group_properties(
            &self,
            ids: Vec<i32>,
            _property_names: Vec<String>,
        ) -> Vec<(i32, MenuProps)> {
            let shown = self.state.lock().map(|s| s.clone()).unwrap_or_default();
            ids.into_iter()
                .filter(|id| (0..=6).contains(id))
                .map(|id| (id, Self::props_for(id, &shown)))
                .collect()
        }

        fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
            let shown = self.state.lock().map(|s| s.clone()).unwrap_or_default();
            Self::props_for(id, &shown)
                .remove(&name)
                .ok_or_else(|| zbus::fdo::Error::InvalidArgs("unknown property".into()))
        }

        fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
            if event_id != "clicked" {
                return;
            }
            let event = match id {
                1 => TrayEvent::Open,
                2 => TrayEvent::TogglePause,
                3 => TrayEvent::Next,
                4 => TrayEvent::Previous,
                6 => TrayEvent::Quit,
                _ => return,
            };
            let _ = self.events.unbounded_send(event);
        }

        fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
            for (id, event_id, data, ts) in events {
                self.event(id, event_id, data, ts);
            }
            Vec::new()
        }

        fn about_to_show(&self, _id: i32) -> bool {
            false
        }

        fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
            (Vec::new(), Vec::new())
        }

        #[zbus(signal)]
        async fn layout_updated(
            emitter: &SignalEmitter<'_>,
            revision: u32,
            parent: i32,
        ) -> zbus::Result<()>;

        #[zbus(property)]
        fn version(&self) -> u32 {
            3
        }

        #[zbus(property)]
        fn text_direction(&self) -> &'static str {
            "ltr"
        }

        #[zbus(property)]
        fn status(&self) -> &'static str {
            "normal"
        }

        #[zbus(property)]
        fn icon_theme_path(&self) -> Vec<String> {
            Vec::new()
        }
    }

    pub fn emit_layout_updated(connection: &Connection, revision: u32) {
        if let Ok(iface) = connection
            .object_server()
            .interface::<_, DbusMenu>(MENU_PATH)
        {
            let _ = zbus::block_on(DbusMenu::layout_updated(
                iface.signal_emitter(),
                revision,
                0,
            ));
        }
        if let Ok(iface) = connection
            .object_server()
            .interface::<_, StatusNotifierItem>(ITEM_PATH)
        {
            let _ = zbus::block_on(StatusNotifierItem::new_title(iface.signal_emitter()));
            let _ = zbus::block_on(StatusNotifierItem::new_tool_tip(iface.signal_emitter()));
        }
    }

    fn register_with_watcher(connection: &Connection, owner: &str, bus_name: &str) -> bool {
        // Address the unique name used by the registration state. If the well-known name is
        // handed to another process between lookup and call, a reply from that new process
        // cannot be mistaken for success with the old one.
        connection
            .call_method(
                Some(owner),
                "/StatusNotifierWatcher",
                Some(WATCHER),
                "RegisterStatusNotifierItem",
                &(bus_name,),
            )
            .is_ok()
    }

    fn watcher_has_owner(connection: &Connection) -> Option<String> {
        connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetNameOwner",
                &(WATCHER,),
            )
            .ok()
            .and_then(|reply| reply.body().deserialize::<String>().ok())
    }

    pub fn start(events: UnboundedSender<TrayEvent>, initial: Shown) -> Option<Tray> {
        let bus_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let state = Arc::new(Mutex::new(initial));
        let revision = Arc::new(AtomicU32::new(1));
        let item = StatusNotifierItem {
            events: events.clone(),
            state: Arc::clone(&state),
            icon_pixmap: build_icon_pixmaps(),
        };
        let menu = DbusMenu {
            events,
            state: Arc::clone(&state),
            revision: Arc::clone(&revision),
        };
        let connection = Builder::session()
            .ok()?
            .name(bus_name.as_str())
            .ok()?
            .serve_at(ITEM_PATH, item)
            .ok()?
            .serve_at(MENU_PATH, menu)
            .ok()?
            .build()
            .ok()?;

        let mut registration = super::registration::WatcherRegistration::default();
        registration.observe(watcher_has_owner(&connection), |owner| {
            register_with_watcher(&connection, owner, &bus_name)
        });

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let conn = connection.clone();
        let thread = std::thread::Builder::new()
            .name("goosic-tray".into())
            .spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(2));
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    registration.observe(watcher_has_owner(&conn), |owner| {
                        register_with_watcher(&conn, owner, &bus_name)
                    });
                }
            })
            .ok()?;

        Some(Tray {
            state,
            revision,
            connection,
            stop,
            thread: Some(thread),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(artist: &str, subtitle: &str) -> Track {
        Track {
            id: "t".into(),
            title: "Afterglow".into(),
            subtitle: subtitle.into(),
            artist: artist.into(),
            artist_id: None,
            album: "Night Windows".into(),
            album_id: None,
            duration: "3:42".into(),
            video_id: "dQw4w9WgXcQ".into(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn snapshot(ad: bool, paused: bool, has_queue: bool) -> MediaSnapshot {
        MediaSnapshot {
            track: Some(track("Signal Fires", "Song")),
            current_time: 12.,
            duration: 180.,
            is_paused: paused,
            owner: Owner::OfficialWebView,
            is_advertisement: ad,
            has_queue,
            transition: goosic_shell_support::navigation::PlaybackTransition::Idle,
            volume: 1.,
            is_muted: false,
            is_ready: true,
        }
    }

    #[test]
    fn tooltip_prefers_artist_then_subtitle_then_title() {
        assert_eq!(format_tooltip(None), "Goosic");
        assert_eq!(
            format_tooltip(Some(&track("Signal Fires", "Song"))),
            "Afterglow — Signal Fires"
        );
        assert_eq!(format_tooltip(Some(&track("", "Song"))), "Afterglow — Song");
        assert_eq!(format_tooltip(Some(&track("", ""))), "Afterglow");
    }

    #[test]
    fn utf16_truncation_keeps_whole_surrogates_and_nul() {
        assert_eq!(
            truncate_utf16("Goosic", 127),
            "Goosic\0".encode_utf16().collect::<Vec<_>>()
        );
        // Emoji is 2 UTF-16 units; cutting at 2 leaves space for 1 unit + '…', so the emoji drops.
        let truncated = truncate_utf16("a😀b", 2);
        assert_eq!(truncated, vec!['a' as u16, '…' as u16, 0]);
        // Cutting at 4 on a 5-unit string keeps the full surrogate pair + '…' (4 + nul = 5).
        let kept = truncate_utf16("a😀bc", 4);
        assert_eq!(kept, "a😀…\0".encode_utf16().collect::<Vec<_>>());
    }

    #[test]
    fn shown_follows_command_availability_and_allows_restored_start() {
        let playing = Shown::from_snapshot(&snapshot(false, false, true), false);
        assert!(playing.playing && playing.can_toggle && playing.can_next && playing.can_previous);

        let ad = Shown::from_snapshot(&snapshot(true, false, true), false);
        assert!(ad.playing && ad.can_toggle && !ad.can_next && !ad.can_previous);

        let mut restored = snapshot(false, true, true);
        restored.owner = Owner::None;
        restored.is_ready = false;
        let waiting = Shown::from_snapshot(&restored, true);
        assert!(
            !waiting.playing && waiting.can_toggle && !waiting.can_next && !waiting.can_previous
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_tray_icon_pixmaps_are_valid_argb32() {
        let pixmaps = linux::build_icon_pixmaps();
        assert_eq!(pixmaps.len(), 2);
        assert_eq!(pixmaps[0].0, 32);
        assert_eq!(pixmaps[0].1, 32);
        assert_eq!(pixmaps[0].2.len(), 32 * 32 * 4);
        assert!(pixmaps[0].2.chunks_exact(4).any(|px| px[0] > 0));
        assert_eq!(pixmaps[1].0, 64);
        assert_eq!(pixmaps[1].1, 64);
        assert_eq!(pixmaps[1].2.len(), 64 * 64 * 4);
        assert!(pixmaps[1].2.chunks_exact(4).any(|px| px[0] > 0));
    }

    #[cfg(windows)]
    #[test]
    fn notify_icon_data_size_matches_win32_abi() {
        // 64-bit Windows NOTIFYICONDATAW is 976 bytes.
        if cfg!(target_pointer_width = "64") {
            assert_eq!(std::mem::size_of::<win::NotifyIconDataW>(), 976);
        }
    }
}

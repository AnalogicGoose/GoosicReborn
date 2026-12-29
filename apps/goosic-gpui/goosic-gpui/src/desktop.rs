//! What is on the screen under a menu that has a window of its own.
//!
//! SparkGlass bends the page beneath it, and a window cannot read the desktop. On Windows the
//! screen can be asked for as it is when the menu opens, and the menu's window draws that under its
//! glass. [`Live`] then keeps that picture as the screen is, for as long as the menu is open, with
//! SparkGlass's reader. Pictures stay in memory, are never written or sent anywhere, and go with the
//! menu.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::mpsc::Receiver;
use gpui::{Bounds, Pixels, RenderImage, Window};
use image::RgbaImage;

/// The system takes a moment to take a closed menu off the screen. One that opens within it uses
/// the picture from before, or it would show the last menu through its glass.
pub const LINGERS: Duration = Duration::from_millis(250);

/// One screen, in its own pixels, with blue first as GPUI wants it.
pub struct Desktop {
    /// Where the picture's top left is among all the screens.
    origin: (i32, i32),
    picture: RgbaImage,
    left: Option<Instant>,
}

impl Desktop {
    /// The `screen` as it is now, or `None` where the system does not show it to an app.
    pub fn see(screen: Bounds<Pixels>, scale: f32) -> Option<Self> {
        let (origin, size) = pixels(screen, scale);
        let picture = system::capture(origin, size)?;
        Some(Self {
            origin,
            picture,
            left: None,
        })
    }

    /// The menu that showed it has closed.
    pub fn leave(&mut self) {
        self.left = Some(Instant::now());
    }

    /// Another menu shows it now.
    pub fn stay(&mut self) {
        self.left = None;
    }

    /// Whether it still holds for a menu that opens now.
    pub fn holds(&self) -> bool {
        self.left.is_none_or(|left| left.elapsed() < LINGERS)
    }

    /// The part a window at `bounds` covers, or `None` when it is not all on this screen.
    pub fn under(&self, bounds: Bounds<Pixels>, scale: f32) -> Option<Arc<RenderImage>> {
        let part = self.part(bounds, scale)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(part)])))
    }

    fn part(&self, bounds: Bounds<Pixels>, scale: f32) -> Option<RgbaImage> {
        let (origin, (width, height)) = pixels(bounds, scale);
        let x = u32::try_from(origin.0 - self.origin.0).ok()?;
        let y = u32::try_from(origin.1 - self.origin.1).ok()?;
        let (across, down) = self.picture.dimensions();
        if width == 0 || height == 0 || x + width > across || y + height > down {
            return None;
        }
        Some(image::imageops::crop_imm(&self.picture, x, y, width, height).to_image())
    }
}

fn pixels(bounds: Bounds<Pixels>, scale: f32) -> ((i32, i32), (u32, u32)) {
    let of = |value: Pixels| (f32::from(value) * scale).round();
    (
        (of(bounds.origin.x) as i32, of(bounds.origin.y) as i32),
        (of(bounds.size.width) as u32, of(bounds.size.height) as u32),
    )
}

/// The part of the screen beneath a window as it changes. Reading stops when it is dropped.
pub struct Live {
    #[cfg(windows)]
    _feed: spark_glass::DesktopFeed,
}

impl Live {
    /// Follows what `window`, which covers `bounds`, lies over, or `None` where the system does not
    /// show it to an app. A picture comes whenever it looks different, and what comes ends when the
    /// screen can no longer be read.
    pub fn follow(window: &Window, bounds: Bounds<Pixels>) -> Option<(Self, Pictures)> {
        system::follow(window, pixels(bounds, window.scale_factor()))
    }
}

/// The newest picture that has not been drawn. A window slower than the screen skips the others.
pub struct Pictures {
    newest: Newest,
    told: Receiver<()>,
}

type Newest = Arc<std::sync::Mutex<Option<RgbaImage>>>;

impl Pictures {
    #[cfg(any(windows, test))]
    fn new() -> (impl FnMut(Option<RgbaImage>) + Send + 'static, Self) {
        let (tell, told) = futures::channel::mpsc::channel(0);
        let newest = Newest::default();
        let slot = newest.clone();
        let mut tell = Some(tell);
        let put = move |picture: Option<RgbaImage>| {
            if picture.is_none() {
                tell = None;
            } else if let Some(tell) = &mut tell {
                *slot.lock().unwrap_or_else(|held| held.into_inner()) = picture;
                // Full: it has been told already, and will find this one.
                let _ = tell.try_send(());
            }
        };
        (put, Self { newest, told })
    }

    pub async fn next(&mut self) -> Option<Arc<RenderImage>> {
        use futures::StreamExt;
        loop {
            self.told.next().await?;
            let picture = self
                .newest
                .lock()
                .unwrap_or_else(|held| held.into_inner())
                .take();
            if let Some(picture) = picture {
                let frame = image::Frame::new(picture);
                return Some(Arc::new(RenderImage::new(vec![frame])));
            }
        }
    }
}

#[cfg(not(windows))]
mod system {
    pub fn capture(_: (i32, i32), _: (u32, u32)) -> Option<image::RgbaImage> {
        None
    }

    pub fn follow(
        _: &gpui::Window,
        _: ((i32, i32), (u32, u32)),
    ) -> Option<(super::Live, super::Pictures)> {
        None
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use spark_glass::{exclude_window, DesktopEvent, DesktopFeed, DesktopRegion};

    use super::{Live, Pictures};

    pub fn follow(
        window: &gpui::Window,
        ((x, y), (width, height)): ((i32, i32), (u32, u32)),
    ) -> Option<(Live, Pictures)> {
        let handle = HasWindowHandle::window_handle(window).ok()?.as_raw();
        let RawWindowHandle::Win32(handle) = handle else {
            return None;
        };
        // Or the menu would see itself through its own glass.
        if !exclude_window(handle.hwnd.get(), true) {
            return None;
        }
        let region = DesktopRegion {
            x,
            y,
            width,
            height,
        };
        let (mut put, pictures) = Pictures::new();
        let feed = DesktopFeed::open(region, move |event| match event {
            DesktopEvent::Picture(picture) => {
                let of = image::RgbaImage::from_raw(picture.width, picture.height, picture.bgra);
                if of.is_some() {
                    put(of);
                }
            }
            DesktopEvent::Ended => put(None),
        });
        let feed = feed
            .inspect_err(|error| log::info!("the menu's glass keeps its first picture: {error}"))
            .ok()?;
        Some((Live { _feed: feed }, pictures))
    }

    const SRCCOPY: u32 = 0x00CC_0020;

    /// `BITMAPINFOHEADER`, which is all of a `BITMAPINFO` that a picture of 32 bits needs.
    #[repr(C)]
    #[derive(Default)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_pels_per_meter: i32,
        y_pels_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(window: isize) -> isize;
        fn ReleaseDC(window: isize, dc: isize) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(dc: isize) -> isize;
        fn DeleteDC(dc: isize) -> i32;
        fn CreateDIBSection(
            dc: isize,
            info: *const BitmapInfoHeader,
            usage: u32,
            bits: *mut *mut c_void,
            section: isize,
            offset: u32,
        ) -> isize;
        fn SelectObject(dc: isize, object: isize) -> isize;
        fn DeleteObject(object: isize) -> i32;
        fn GdiFlush() -> i32;
        fn BitBlt(
            to: isize,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            from: isize,
            from_x: i32,
            from_y: i32,
            operation: u32,
        ) -> i32;
    }

    pub fn capture(origin: (i32, i32), size: (u32, u32)) -> Option<image::RgbaImage> {
        let width = i32::try_from(size.0).ok().filter(|width| *width > 0)?;
        let height = i32::try_from(size.1).ok().filter(|height| *height > 0)?;
        let bytes = size.0 as usize * size.1 as usize * 4;
        let info = BitmapInfoHeader {
            size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            width,
            // Negative: the first row is the top one.
            height: -height,
            planes: 1,
            bit_count: 32,
            ..Default::default()
        };
        // SAFETY: every handle made here is let go of here, and the bits are read while the bitmap
        // that owns them is alive and nothing is still being drawn into it.
        let bits = unsafe {
            let screen = GetDC(0);
            if screen == 0 {
                return None;
            }
            let copy = CreateCompatibleDC(screen);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(screen, &info, 0, &mut bits, 0, 0);
            let mut read = None;
            if copy != 0 && bitmap != 0 && !bits.is_null() {
                let before = SelectObject(copy, bitmap);
                let (x, y) = origin;
                if BitBlt(copy, 0, 0, width, height, screen, x, y, SRCCOPY) != 0 {
                    GdiFlush();
                    read = Some(std::slice::from_raw_parts(bits.cast::<u8>(), bytes).to_vec());
                }
                SelectObject(copy, before);
            }
            if bitmap != 0 {
                DeleteObject(bitmap);
            }
            if copy != 0 {
                DeleteDC(copy);
            }
            ReleaseDC(0, screen);
            read
        };
        let mut bits = bits?;
        // GDI leaves the fourth byte alone, which would make the picture clear.
        bits.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
        image::RgbaImage::from_raw(size.0, size.1, bits)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};

    use super::*;

    #[test]
    fn a_menu_gets_the_part_of_its_own_screen_that_it_covers() {
        // A second screen to the left of the first, at 150 percent.
        let desktop = Desktop {
            origin: (-300, 30),
            picture: RgbaImage::from_fn(300, 150, |x, y| image::Rgba([x as u8, y as u8, 0, 255])),
            left: None,
        };
        let at = |x: f32, y: f32| Bounds::new(point(px(x), px(y)), size(px(20.), px(10.)));
        let part = desktop.part(at(-180., 40.), 1.5).unwrap();
        assert_eq!(part.dimensions(), (30, 15));
        assert_eq!(part.get_pixel(0, 0).0, [30, 30, 0, 255]);
        assert!(desktop.part(at(-210., 40.), 1.5).is_none());
        assert!(desktop.part(at(-10., 40.), 1.5).is_none());
    }

    #[test]
    fn a_slow_window_gets_the_newest_picture_and_hears_the_end() {
        use futures::executor::block_on;
        let of = |shade| Some(RgbaImage::from_pixel(1, 1, image::Rgba([shade, 0, 0, 255])));
        let (mut put, mut pictures) = Pictures::new();
        [1, 2, 3].into_iter().for_each(|shade| put(of(shade)));
        let shown = block_on(pictures.next()).unwrap();
        assert_eq!(shown.as_bytes(0).unwrap()[0], 3);
        put(of(4));
        put(None);
        put(of(5));
        let shown = block_on(pictures.next()).unwrap();
        assert_eq!(shown.as_bytes(0).unwrap()[0], 4);
        assert!(block_on(pictures.next()).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_shows_its_screen() {
        let picture = system::capture((0, 0), (64, 48)).expect("a picture of the screen");
        assert_eq!(picture.dimensions(), (64, 48));
        assert!(picture.pixels().all(|pixel| pixel.0[3] == 255));
    }
}

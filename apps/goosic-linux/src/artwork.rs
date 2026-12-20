//! Catalog artwork, fetched anonymously and cached on disk.
//!
//! Which hosts may be fetched, how large a thumbnail may be, how many fetches run at once and what
//! a URL is cached as are shared rules from `goosic-shell-support`; what is here is the Linux half.
//! The session is libsoup's own and is given no cookie jar, so a thumbnail request can never become
//! an authenticated one: artwork is public CDN content, fetched as anonymously as a catalog read.
//! Files live in the XDG cache directory, because they can always be fetched again.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

use goosic_shell_support::artwork::{
    cache_key, cover_aspect, fit_cover, is_allowed, MAX_BYTES, MAX_CONCURRENT_FETCHES,
};
use goosic_shell_support::lyrics_motion::PAUSED_COVER_SCALE;
use gtk::prelude::*;
use gtk::{gdk, glib};
use soup::prelude::*;

/// Decoded textures kept in memory. Past this the map is emptied and refilled from disk, which is
/// cheap, rather than tracking recency for a cache this small.
const MEMORY_LIMIT: usize = 400;

const TIMEOUT_SECONDS: u32 = 15;

enum ArtworkTarget {
    Image(glib::WeakRef<gtk::Image>),
    Picture(glib::WeakRef<gtk::Picture>),
}

impl ArtworkTarget {
    fn deliver(&self, texture: &gdk::Texture) {
        match self {
            Self::Image(weak) => {
                if let Some(image) = weak.upgrade() {
                    image.set_paintable(Some(texture));
                }
            }
            Self::Picture(weak) => {
                if let Some(picture) = weak.upgrade() {
                    picture.set_paintable(Some(texture));
                }
            }
        }
    }
}

pub struct ArtworkCache {
    directory: PathBuf,
    session: soup::Session,
    textures: RefCell<HashMap<String, gdk::Texture>>,
    /// Widgets waiting for a URL. Held weakly: a row scrolled away is not kept alive by artwork.
    waiting: RefCell<HashMap<String, Vec<ArtworkTarget>>>,
    in_flight: RefCell<HashSet<String>>,
    queued: RefCell<VecDeque<String>>,
    /// URLs that failed or were refused, so a broken image is not retried on every bind.
    failed: RefCell<HashSet<String>>,
}

impl ArtworkCache {
    pub fn new() -> Rc<ArtworkCache> {
        let session = soup::Session::new();
        session.set_timeout(TIMEOUT_SECONDS);
        Rc::new(ArtworkCache {
            directory: glib::user_cache_dir().join("goosic").join("artwork"),
            session,
            textures: RefCell::default(),
            waiting: RefCell::default(),
            in_flight: RefCell::default(),
            queued: RefCell::default(),
            failed: RefCell::default(),
        })
    }

    /// Shows `remote` in `image` now if it is cached, and as soon as it arrives otherwise. The image
    /// keeps whatever it showed until then, and for good if the fetch fails: artwork is decoration.
    pub fn show(self: &Rc<Self>, remote: Option<&str>, image: &gtk::Image) {
        let Some(remote) = remote.filter(|remote| !remote.is_empty()) else {
            return;
        };
        if let Some(texture) = self.cached(remote) {
            image.set_paintable(Some(&texture));
            return;
        }
        if self.failed.borrow().contains(remote) {
            return;
        }
        self.waiting
            .borrow_mut()
            .entry(remote.to_owned())
            .or_default()
            .push(ArtworkTarget::Image(image.downgrade()));
        self.schedule(remote);
    }

    /// Shows `remote` in `picture` (which scales and crops cleanly with `ContentFit::Cover`).
    pub fn show_picture(self: &Rc<Self>, remote: Option<&str>, picture: &gtk::Picture) {
        let Some(remote) = remote.filter(|remote| !remote.is_empty()) else {
            return;
        };
        if let Some(texture) = self.cached(remote) {
            picture.set_paintable(Some(&texture));
            return;
        }
        if self.failed.borrow().contains(remote) {
            return;
        }
        self.waiting
            .borrow_mut()
            .entry(remote.to_owned())
            .or_default()
            .push(ArtworkTarget::Picture(picture.downgrade()));
        self.schedule(remote);
    }

    /// Shows `remote` immediately and, when a larger YouTube/Google variant exists, also fetches
    /// the high-resolution cover so Full Player and Mini Player artwork stays crisp.
    pub fn show_high_res_picture(self: &Rc<Self>, remote: Option<&str>, picture: &gtk::Picture) {
        let Some(remote) = remote.filter(|remote| !remote.is_empty()) else {
            return;
        };
        if let Some(upgraded) = crate::cover::high_resolution_variant(remote, 1080) {
            if let Some(texture) = self.cached(&upgraded) {
                picture.set_paintable(Some(&texture));
                return;
            }
            self.show_picture(Some(remote), picture);
            self.show_picture(Some(&upgraded), picture);
        } else {
            self.show_picture(Some(remote), picture);
        }
    }

    fn file_for(&self, remote: &str) -> PathBuf {
        self.directory.join(format!("{}.img", cache_key(remote)))
    }

    fn cached(&self, remote: &str) -> Option<gdk::Texture> {
        if let Some(texture) = self.textures.borrow().get(remote) {
            return Some(texture.clone());
        }
        let file = self.file_for(remote);
        if !file.exists() {
            return None;
        }
        match gdk::Texture::from_filename(&file) {
            Ok(texture) => {
                self.remember(remote, &texture);
                Some(texture)
            }
            Err(_) => {
                // Only decodable files are written, so this one was damaged; fetch it again.
                let _ = std::fs::remove_file(&file);
                None
            }
        }
    }

    fn remember(&self, remote: &str, texture: &gdk::Texture) {
        let mut textures = self.textures.borrow_mut();
        if textures.len() >= MEMORY_LIMIT {
            textures.clear();
        }
        textures.insert(remote.to_owned(), texture.clone());
    }

    fn schedule(self: &Rc<Self>, remote: &str) {
        if self.in_flight.borrow().contains(remote)
            || self.queued.borrow().iter().any(|q| q == remote)
        {
            return;
        }
        if !is_allowed(remote) {
            self.give_up(remote);
            return;
        }
        if self.in_flight.borrow().len() >= MAX_CONCURRENT_FETCHES {
            self.queued.borrow_mut().push_back(remote.to_owned());
            return;
        }
        self.start(remote.to_owned());
    }

    fn start(self: &Rc<Self>, remote: String) {
        let Ok(message) = soup::Message::new("GET", &remote) else {
            self.give_up(&remote);
            return;
        };
        self.in_flight.borrow_mut().insert(remote.clone());
        let fetched = self
            .session
            .send_and_read_future(&message, glib::Priority::LOW);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = fetched.await;
            let Some(cache) = weak.upgrade() else {
                return;
            };
            cache.in_flight.borrow_mut().remove(&remote);
            let decoded = match result {
                Ok(bytes)
                    if message.status() == soup::Status::Ok
                        && !bytes.is_empty()
                        && bytes.len() <= MAX_BYTES =>
                {
                    gdk::Texture::from_bytes(&bytes)
                        .ok()
                        .map(|texture| (texture, bytes))
                }
                _ => None,
            };
            match decoded {
                Some((texture, bytes)) => {
                    cache.store(&remote, &bytes);
                    cache.remember(&remote, &texture);
                    cache.deliver(&remote, &texture);
                }
                None => cache.give_up(&remote),
            }
            cache.start_queued();
        });
    }

    fn start_queued(self: &Rc<Self>) {
        loop {
            if self.in_flight.borrow().len() >= MAX_CONCURRENT_FETCHES {
                return;
            }
            let Some(next) = self.queued.borrow_mut().pop_front() else {
                return;
            };
            self.start(next);
        }
    }

    /// Writes beside the destination and renames, so a half-written file is never read back as a
    /// cache entry. A failure only costs a fetch next time.
    fn store(&self, remote: &str, bytes: &[u8]) {
        let file = self.file_for(remote);
        let partial = file.with_extension("partial");
        let written = std::fs::create_dir_all(&self.directory)
            .and_then(|()| std::fs::write(&partial, bytes))
            .and_then(|()| std::fs::rename(&partial, &file));
        if written.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
    }

    fn deliver(&self, remote: &str, texture: &gdk::Texture) {
        let targets = self.waiting.borrow_mut().remove(remote).unwrap_or_default();
        for target in &targets {
            target.deliver(texture);
        }
    }

    fn give_up(&self, remote: &str) {
        self.failed.borrow_mut().insert(remote.to_owned());
        self.waiting.borrow_mut().remove(remote);
    }
}

/// The playing cover's width over its height, from the picture it shows, or square before one
/// has arrived. `cover_aspect` keeps it between 9:16 and 16:9.
pub fn picture_aspect(picture: &gtk::Picture) -> f64 {
    picture.paintable().map_or(1.0, |paintable| {
        cover_aspect(
            f64::from(paintable.intrinsic_width()),
            f64::from(paintable.intrinsic_height()),
        )
    })
}

/// Gives a now-playing cover slot the shape of its picture, as macOS and Windows do since 0.4.4:
/// square for a song, wide for a music video, never cropped. The cover fits the `base` square it
/// used to fill, so a wide one is as wide and shorter and the controls below move to meet it.
/// While `paused` it steps back to `PAUSED_COVER_SCALE` inside that same footprint, so pausing
/// never moves the controls. `slot` holds an overlay whose top child is the picture.
pub fn size_cover_slot(slot: &gtk::Box, base: i32, paused: bool) {
    let base = base.max(1);
    let picture = slot
        .first_child()
        .and_downcast::<gtk::Overlay>()
        .and_then(|overlay| overlay.last_child())
        .and_downcast::<gtk::Picture>();
    let aspect = picture.as_ref().map_or(1.0, picture_aspect);
    let side = f64::from(base);
    let (full_width, full_height) = fit_cover(aspect, side, side);
    let scale = if paused { PAUSED_COVER_SCALE } else { 1.0 };
    let (width, height) = fit_cover(aspect, side * scale, side * scale);
    let (width, height) = (
        (width.round() as i32).max(1),
        (height.round() as i32).max(1),
    );
    let pad_x = ((full_width.round() as i32) - width).max(0) / 2;
    let pad_y = ((full_height.round() as i32) - height).max(0) / 2;
    slot.set_size_request(width, height);
    slot.set_margin_start(pad_x);
    slot.set_margin_end(pad_x);
    slot.set_margin_top(pad_y);
    slot.set_margin_bottom(pad_y);
    if let Some(picture) = picture {
        picture.set_size_request(width, height);
    }
}

/// Re-sizes `slot` whenever its picture changes, because the shape is known only once the
/// artwork has loaded. `base` and `paused` are read at that moment.
pub fn follow_cover_shape(
    slot: &gtk::Box,
    picture: &gtk::Picture,
    base: Rc<std::cell::Cell<i32>>,
    paused: Rc<std::cell::Cell<bool>>,
) {
    let slot = slot.downgrade();
    picture.connect_paintable_notify(move |_| {
        if let Some(slot) = slot.upgrade() {
            size_cover_slot(&slot, base.get(), paused.get());
        }
    });
}

#[cfg(test)]
mod shape_tests {
    use goosic_shell_support::artwork::fit_cover;

    #[test]
    fn a_video_cover_keeps_its_width_and_loses_height_in_the_square_it_used_to_fill() {
        let (width, height) = fit_cover(16.0 / 9.0, 360.0, 360.0);
        assert_eq!(width, 360.0);
        assert_eq!(height.round(), 203.0);
    }
}

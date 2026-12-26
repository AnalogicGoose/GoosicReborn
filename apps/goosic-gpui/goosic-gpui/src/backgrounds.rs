//! Device-local browsing backgrounds. A user-picked static image is decoded once, bounded,
//! flattened and re-encoded before it is ever saved. No original path, metadata or network
//! resource is retained. Appearance-specific pixels are baked off the window thread.

use std::{
    fs::{self, File, OpenOptions},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use goosic_gpui::state::{Place, ShellState};
use goosic_gpui_kit::Theme;
use goosic_protocol::Owner;
use goosic_shell_support::{
    bridge::GUEST_PROFILE_ID,
    catalog::Track,
    navigation::{EntityReference, Route},
};
use gpui::{
    div, img, prelude::*, AnyElement, App, Context, Entity, Global, ObjectFit, PathPromptOptions,
    RenderImage,
};
use image::{
    imageops::FilterType, DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const MAX_FILE: u64 = 20 * 1024 * 1024;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_EDGE: u32 = 8192;
const OUT_WIDTH: u32 = 1600;
const OUT_HEIGHT: u32 = 1000;
// Every pixel of the opaque photo meets the neutral secondary-text contrast floor
// in its appearance. A fixed darker or lighter scrim is not enough in all renderers.
const DARK_MAX: f32 = 46.;
const LIGHT_MIN: f32 = 225.;

/// How a listener's own photos fit a browsing surface. This does not apply to any
/// catalog cover, and changes only layout: the saved derivative is never recropped.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PhotoFraming {
    #[default]
    Fill,
    Fit,
}

impl PhotoFraming {
    fn object_fit(self) -> ObjectFit {
        match self {
            Self::Fill => ObjectFit::Cover,
            Self::Fit => ObjectFit::Contain,
        }
    }

    /// The editor and browsing use the same drawing path. A neutral, opaque matte in
    /// Fit's empty space keeps text readable even over transparent window materials.
    pub fn layer(self, image: Arc<RenderImage>, theme: &Theme) -> AnyElement {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .bg(theme.colors.background)
            .child(img(image).size_full().object_fit(self.object_fit()))
            .into_any_element()
    }
}

type PhotoResult<T> = Result<T, &'static str>;
const INVALID_IMAGE: &str = "Choose a still JPEG or PNG, up to 20 MB and 24 megapixels.";
const SAVE_FAILED: &str = "The photo couldn't be saved. Your browsing background wasn't changed.";
const REMOVE_FAILED: &str = "The saved photo couldn't be removed. Try again.";
const CLEAR_FAILED: &str = "Some personal song photos couldn't be removed. Try again.";
const PHOTO_BUSY: &str = "Another Goosic copy is using photo storage. Try again after it finishes.";
const PHOTO_LOCK_FAILED: &str =
    "Photo storage couldn't be opened safely. Check the settings folder.";
const PHOTO_LOCK: &str = ".photo-store.lock";
const SONG_LIMIT: &str =
    "This profile has reached its photo storage limit. Remove a personal photo first.";
const MAX_SONG_PHOTOS: usize = 32;
const MAX_SONG_BYTES: u64 = 64 * 1024 * 1024;

/// The web host accepts only the canonical lower-case hyphenated spelling. Avoid an
/// allocation on each position sample and distinguish the signed-in identity from guest.
fn canonical_profile_spelling(raw: &str) -> bool {
    raw.len() == 36
        && raw.bytes().enumerate().all(|(at, byte)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
            }
        })
}

fn canonical_photo_profile(raw: &str) -> Option<Uuid> {
    if !canonical_profile_spelling(raw) {
        return None;
    }
    let id = Uuid::parse_str(raw).ok()?;
    (!id.is_nil() && id != GUEST_PROFILE_ID).then_some(id)
}

/// Bind the private image to the canonical WebView identity, not the account list
/// slot (renewal reuses that slot for a newly signed-in profile). The acknowledged
/// playback sample must still name the active slot separately.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SongBinding {
    profile: Option<Uuid>,
    video: Option<String>,
}

impl SongBinding {
    fn scope<'a>(
        state: &'a ShellState,
        track: Option<&'a Track>,
    ) -> Option<(Option<Uuid>, Option<&'a Track>)> {
        if !state.account_metadata_available()
            || state.accounts_refreshing()
            || state.account_busy()
            || state.session_expired
            || !state.host_is_ready()
        {
            return None;
        }
        let account = state.account();
        let slot = account.map(|account| account.id.as_str());
        if slot.is_some_and(str::is_empty)
            || state.accounts.as_ref()?.active_account_id.as_deref() != slot
        {
            return None;
        }
        let profile = match account {
            Some(account) => {
                let id = canonical_photo_profile(&account.webkit_profile_id)?;
                if Uuid::parse_str(&account.id).ok() == Some(id) {
                    return None;
                }
                Some(id)
            }
            None => None, // only a confirmed guest snapshot with a ready host
        };
        let confirmed = !state.advertisement
            && state.player.as_ref().is_some_and(|sample| {
                sample.owner == Owner::OfficialWebView
                    && sample.sample_sequence > 0
                    && sample.account_id.as_deref() == slot
            });
        Some((
            profile,
            track.filter(|track| confirmed && !track.video_id.is_empty()),
        ))
    }

    fn owned(scope: Option<(Option<Uuid>, Option<&Track>)>) -> (Option<Self>, Option<String>) {
        scope
            .map(|(profile, track)| {
                (
                    Some(Self {
                        profile,
                        video: track.map(|track| track.video_id.clone()),
                    }),
                    track.map(|track| track.title.clone()),
                )
            })
            .unwrap_or((None, None))
    }

    fn folder(&self, root: &Path) -> PathBuf {
        // Never use a file name supplied by the service. Guest and signed-in profiles
        // occupy distinct domains. The digest is an identifier, not encryption.
        let mut hash = Sha256::new();
        // Version 2 intentionally leaves the old slot-keyed namespace unreachable.
        // The device-level explicit clear can still remove those copied images.
        hash.update(b"goosic-song-photo-profile/v2");
        match &self.profile {
            Some(profile) => {
                hash.update([1]);
                hash.update(profile.as_bytes());
            }
            None => hash.update([0]),
        }
        root.join(hex_digest(hash))
    }

    fn path(&self, root: &Path) -> Option<PathBuf> {
        let video = self.video.as_ref()?;
        let folder = self.folder(root);
        let mut hash = Sha256::new();
        hash.update(b"goosic-song-photo-track/v1");
        hash.update(folder.file_name()?.to_str()?.as_bytes());
        hash.update(video.as_bytes());
        Some(folder.join(format!("{}.png", hex_digest(hash))))
    }
}

fn hex_digest(hash: Sha256) -> String {
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Windows directory junctions and other reparse points must not turn a local
/// photo operation into a different path. Unix symlinks are likewise excluded.
fn managed_plain(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & REPARSE_POINT == 0 && !metadata.file_type().is_symlink()
    }
    #[cfg(not(windows))]
    {
        !metadata.file_type().is_symlink()
    }
}

fn lock_error(error: &str) -> bool {
    matches!(error, PHOTO_BUSY | PHOTO_LOCK_FAILED)
}

/// Constructed only after a successful exclusive acquisition. Explicitly unlock
/// before closing: on Unix a child forked elsewhere in the process can temporarily
/// inherit a descriptor even with close-on-exec. Closing our handle alone would
/// leave the completed operation's lock held until that child executes or exits.
struct PhotoStoreLock(File);

impl Drop for PhotoStoreLock {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            log::warn!("could not release photo store lock: {error}");
        }
    }
}

/// Every managed read, write and removal holds this same OS advisory lock on its
/// worker. It is a fixed empty app-owned file, never truncated or unlinked by Goosic.
/// After a crash the OS still releases the lock when all inherited handles close.
fn photo_store_lock(settings: &Path) -> PhotoResult<PhotoStoreLock> {
    fs::create_dir_all(settings).map_err(|_| PHOTO_LOCK_FAILED)?;
    let directory = fs::symlink_metadata(settings).map_err(|_| PHOTO_LOCK_FAILED)?;
    if !directory.file_type().is_dir() || !managed_plain(&directory) {
        return Err(PHOTO_LOCK_FAILED);
    }
    let path = settings.join(PHOTO_LOCK);
    let valid = |metadata: &fs::Metadata| {
        metadata.file_type().is_file() && managed_plain(metadata) && metadata.len() == 0
    };
    match fs::symlink_metadata(&path) {
        Ok(metadata) if valid(&metadata) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => return Err(PHOTO_LOCK_FAILED),
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Race-safe refusal of a replacement symlink or blocking FIFO.
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const OPEN_REPARSE_POINT: u32 = 0x00200000;
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    let lock = options.open(&path).map_err(|_| PHOTO_LOCK_FAILED)?;
    let opened = lock.metadata().map_err(|_| PHOTO_LOCK_FAILED)?;
    let named = fs::symlink_metadata(&path).map_err(|_| PHOTO_LOCK_FAILED)?;
    if !valid(&opened) || !valid(&named) {
        return Err(PHOTO_LOCK_FAILED);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.dev() != named.dev() || opened.ino() != named.ino() {
            return Err(PHOTO_LOCK_FAILED);
        }
    }
    match lock.try_lock() {
        Ok(()) => Ok(PhotoStoreLock(lock)),
        Err(std::fs::TryLockError::WouldBlock) => Err(PHOTO_BUSY),
        Err(std::fs::TryLockError::Error(_)) => Err(PHOTO_LOCK_FAILED),
    }
}

fn global_store_lock(path: &Path) -> PhotoResult<PhotoStoreLock> {
    photo_store_lock(path.parent().ok_or(PHOTO_LOCK_FAILED)?)
}

fn song_store_lock(root: &Path) -> PhotoResult<PhotoStoreLock> {
    // root is the fixed "song-photos" child of settings, not a user-provided path.
    if root.file_name().and_then(|name| name.to_str()) != Some("song-photos") {
        return Err(PHOTO_LOCK_FAILED);
    }
    photo_store_lock(root.parent().ok_or(PHOTO_LOCK_FAILED)?)
}

fn song_folder_lock(folder: &Path) -> PhotoResult<PhotoStoreLock> {
    song_store_lock(folder.parent().ok_or(PHOTO_LOCK_FAILED)?)
}

/// Don't follow unexpected links within the app-owned song-photo store. The setting
/// directory itself is the same trusted application directory as preferences.
fn check_song_folder(folder: &Path, create: bool) -> std::io::Result<bool> {
    let root = folder
        .parent()
        .ok_or_else(|| std::io::Error::other("missing photo root"))?;
    if create {
        if let Some(settings) = root.parent() {
            fs::create_dir_all(settings)?;
        }
    }
    for part in [root, folder] {
        match fs::symlink_metadata(part) {
            Ok(metadata) if metadata.file_type().is_dir() && managed_plain(&metadata) => {}
            Ok(_) => return Err(std::io::Error::other("unexpected photo folder")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if !create {
                    return Ok(false);
                }
                let mut options = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    options.mode(0o700);
                }
                options.create(part)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

fn managed_digest(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn managed_song_file(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("png" | "partial")
    ) && managed_digest(stem)
}

fn song_files(folder: &Path) -> std::io::Result<Vec<(PathBuf, u64)>> {
    let mut files = Vec::new();
    if !check_song_folder(folder, false)? {
        return Ok(files);
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if managed_song_file(&path) {
            let metadata = fs::symlink_metadata(&path)?;
            if !metadata.file_type().is_file() || !managed_plain(&metadata) {
                return Err(std::io::Error::other("unexpected song photo"));
            }
            files.push((path, metadata.len()));
        }
    }
    Ok(files)
}

fn save_song(path: &Path, bytes: &[u8]) -> PhotoResult<()> {
    let folder = path.parent().ok_or(SAVE_FAILED)?;
    let _lock = song_folder_lock(folder)?;
    check_song_folder(folder, true).map_err(|_| SAVE_FAILED)?;
    let stage = stage_path(path);
    let files = song_files(folder).map_err(|_| SAVE_FAILED)?;
    let others = files
        .iter()
        .filter(|(other, _)| other != path && other != &stage);
    // Interrupted staging files count toward the byte cap; replacing this exact song
    // remains possible at the limit. No other photo is automatically evicted.
    let count = others
        .clone()
        .filter(|(other, _)| other.extension().is_some_and(|ext| ext == "png"))
        .count();
    let total = others.fold(bytes.len() as u64, |sum, (_, size)| {
        sum.saturating_add(*size)
    });
    if count >= MAX_SONG_PHOTOS || total > MAX_SONG_BYTES {
        return Err(SONG_LIMIT);
    }
    save_derivative_unlocked(path, bytes)
}

fn load_song(path: &Path) -> PhotoResult<Option<Prepared>> {
    let folder = path.parent().ok_or(INVALID_IMAGE)?;
    let _lock = song_folder_lock(folder)?;
    if !check_song_folder(folder, false).map_err(|_| INVALID_IMAGE)? {
        return Ok(None);
    }
    load_derivative_unlocked(path)
}

fn remove_song(path: &Path) -> PhotoResult<()> {
    let folder = path.parent().ok_or(REMOVE_FAILED)?;
    let _lock = song_folder_lock(folder)?;
    if !check_song_folder(folder, false).map_err(|_| REMOVE_FAILED)? {
        return Ok(());
    }
    remove_derivative_unlocked(path)
}

fn clear_song_folder(folder: &Path) -> PhotoResult<()> {
    let _lock = song_folder_lock(folder)?;
    clear_song_folder_unlocked(folder)
}

fn clear_song_folder_unlocked(folder: &Path) -> PhotoResult<()> {
    for (path, _) in song_files(folder).map_err(|_| REMOVE_FAILED)? {
        remove_if_present(&path).map_err(|_| REMOVE_FAILED)?;
    }
    Ok(())
}

/// Explicit device-level deletion also reaches guest and formerly removed accounts.
/// Only the app's exact two-level digest namespace is considered; no recursion, other
/// directories, unrelated files, or links. A blocked folder doesn't spare other safe
/// folders, and a partial failure is reported rather than represented as a full reset.
fn clear_song_store(root: &Path) -> PhotoResult<()> {
    let _lock = song_store_lock(root)?;
    clear_song_store_unlocked(root)
}

fn clear_song_store_unlocked(root: &Path) -> PhotoResult<()> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.file_type().is_dir() && managed_plain(&metadata) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        _ => return Err(CLEAR_FAILED),
    }
    let mut failed = false;
    for entry in fs::read_dir(root).map_err(|_| CLEAR_FAILED)? {
        match entry {
            Ok(entry) => {
                if entry.file_name().to_str().is_some_and(managed_digest)
                    && clear_song_folder_unlocked(&entry.path()).is_err()
                {
                    failed = true;
                }
            }
            Err(_) => failed = true,
        }
    }
    if failed {
        Err(CLEAR_FAILED)
    } else {
        Ok(())
    }
}

struct Prepared {
    dark: RgbaImage,
    light: RgbaImage,
    png: Vec<u8>,
}

/// PNG's animation control is a chunk, not an arbitrary byte pattern in the compressed data.
fn animated_png(bytes: &[u8]) -> bool {
    let Some(mut rest) = bytes.get(8..) else {
        return false;
    };
    while rest.len() >= 12 {
        let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        if &rest[4..8] == b"acTL" {
            return true;
        }
        let Some(end) = size.checked_add(12) else {
            return false;
        };
        let Some(next) = rest.get(end..) else {
            return false;
        };
        rest = next;
    }
    false
}

fn read_bounded(path: &Path) -> PhotoResult<Vec<u8>> {
    let metadata = fs::metadata(path).map_err(|_| INVALID_IMAGE)?;
    if !metadata.is_file() || metadata.len() > MAX_FILE {
        return Err(INVALID_IMAGE);
    }
    let file = File::open(path).map_err(|_| INVALID_IMAGE)?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID_IMAGE)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(INVALID_IMAGE);
    }
    Ok(bytes)
}

/// Compress the image's tonal range into the existing neutral reading surface.
/// A dark photograph needs less tint than a bright one, and vice versa.
fn tones(source: &RgbaImage) -> (RgbaImage, RgbaImage) {
    let (min, max) = source.pixels().fold((255u8, 0u8), |(min, max), pixel| {
        pixel.0[..3]
            .iter()
            .fold((min, max), |(min, max), v| (min.min(*v), max.max(*v)))
    });
    let dark_strength = if f32::from(max) > DARK_MAX {
        ((f32::from(max) - DARK_MAX) / (f32::from(max) - 28.)).max(0.25)
    } else {
        0.25
    };
    let light_strength = if f32::from(min) < LIGHT_MIN {
        ((LIGHT_MIN - f32::from(min)) / (251. - f32::from(min))).max(0.25)
    } else {
        0.25
    };
    let tint = |base: [u8; 3], amount: f32| {
        let mut result = source.clone();
        for pixel in result.pixels_mut() {
            for c in 0..3 {
                pixel.0[c] = (f32::from(pixel.0[c]) * (1. - amount) + f32::from(base[c]) * amount)
                    .round() as u8;
            }
            pixel.0[3] = 255;
        }
        result
    };
    (
        tint([28, 28, 28], dark_strength),
        tint([251, 251, 253], light_strength),
    )
}

fn prepare(bytes: &[u8]) -> PhotoResult<Prepared> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(INVALID_IMAGE);
    }
    let format = image::guess_format(bytes).map_err(|_| INVALID_IMAGE)?;
    if !matches!(format, ImageFormat::Jpeg | ImageFormat::Png)
        || (format == ImageFormat::Png && animated_png(bytes))
    {
        return Err(INVALID_IMAGE);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(MAX_PIXELS * 8);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| INVALID_IMAGE)?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > MAX_PIXELS
        || decoder.total_bytes() > MAX_PIXELS * 4
    {
        return Err(INVALID_IMAGE);
    }
    let orientation = decoder.orientation().map_err(|_| INVALID_IMAGE)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| INVALID_IMAGE)?;
    image.apply_orientation(orientation);
    let mut photo = if image.width() > OUT_WIDTH || image.height() > OUT_HEIGHT {
        image
            .resize(OUT_WIDTH, OUT_HEIGHT, FilterType::Triangle)
            .to_rgba8()
    } else {
        image.to_rgba8()
    };
    // Flatten transparency before storing the derivative, keeping it independent of
    // compositing/color-space behavior and preventing hidden pixels being retained.
    for pixel in photo.pixels_mut() {
        let alpha = u32::from(pixel.0[3]);
        for i in 0..3 {
            pixel.0[i] = ((u32::from(pixel.0[i]) * alpha + 128 * (255 - alpha) + 127) / 255) as u8;
        }
        pixel.0[3] = 255;
    }
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(photo.clone())
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| INVALID_IMAGE)?;
    let (mut dark, mut light) = tones(&photo);
    // GPUI's RenderImage expects BGRA. Do even this conversion on the worker,
    // keeping the UI thread free of pixel loops.
    for picture in [&mut dark, &mut light] {
        for pixel in picture.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
    }
    Ok(Prepared {
        dark,
        light,
        png: png.into_inner(),
    })
}

fn stage_path(path: &Path) -> PathBuf {
    path.with_extension("partial")
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The only destination is a fixed app-owned file; it is never a user-supplied path.
/// One serialized operation at a time, with a private staged copy and atomic replacement.
fn save_derivative(path: &Path, bytes: &[u8]) -> PhotoResult<()> {
    let _lock = global_store_lock(path)?;
    save_derivative_unlocked(path, bytes)
}

fn save_derivative_unlocked(path: &Path, bytes: &[u8]) -> PhotoResult<()> {
    let stage = stage_path(path);
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        remove_if_present(&stage)?;
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&stage)?;
        file.write_all(bytes)?;
        crate::files::sync(&file)?;
        drop(file);
        fs::rename(&stage, path)
    };
    if write().is_err() {
        let _ = remove_if_present(&stage);
        return Err(SAVE_FAILED);
    }
    Ok(())
}

fn remove_derivative(path: &Path) -> PhotoResult<()> {
    let _lock = global_store_lock(path)?;
    remove_derivative_unlocked(path)
}

fn remove_derivative_unlocked(path: &Path) -> PhotoResult<()> {
    remove_if_present(&stage_path(path))
        .and_then(|_| remove_if_present(path))
        .map_err(|_| REMOVE_FAILED)
}

/// A stale staging file is ours; delete it after an interrupted save. Never follow an
/// unexpected link for a retained background. A broken derivative falls back to the old
/// artwork preference, and Reset can remove it explicitly.
fn load_derivative(path: &Path) -> PhotoResult<Option<Prepared>> {
    let _lock = global_store_lock(path)?;
    load_derivative_unlocked(path)
}

fn load_derivative_unlocked(path: &Path) -> PhotoResult<Option<Prepared>> {
    // Another cooperating process cannot be writing this deterministic stage while
    // we hold the store lock. A failed cleanup is an error, not a successful load.
    remove_if_present(&stage_path(path)).map_err(|_| INVALID_IMAGE)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() && managed_plain(&metadata) => {
            prepare(&read_bounded(path)?).map(Some)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(INVALID_IMAGE),
    }
}

#[derive(Clone)]
struct Photo {
    dark: Arc<RenderImage>,
    light: Arc<RenderImage>,
}

impl Photo {
    fn new(dark: RgbaImage, light: RgbaImage) -> Self {
        fn frame(bgra: RgbaImage) -> Arc<RenderImage> {
            Arc::new(RenderImage::new(vec![image::Frame::new(bgra)]))
        }
        Self {
            dark: frame(dark),
            light: frame(light),
        }
    }

    fn draw(&self, dark: bool) -> Arc<RenderImage> {
        if dark {
            self.dark.clone()
        } else {
            self.light.clone()
        }
    }

    fn release(self, cx: &mut App) {
        cx.drop_image(self.dark, None);
        cx.drop_image(self.light, None);
    }
}

struct Candidate {
    photo: Photo,
    png: Arc<[u8]>,
}

impl From<Prepared> for Candidate {
    fn from(value: Prepared) -> Self {
        Self {
            photo: Photo::new(value.dark, value.light),
            png: value.png.into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Operation {
    Idle,
    Loading,
    Choosing,
    Applying,
    Clearing,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClearScope {
    Profile,
    Device,
}

pub struct Backgrounds {
    path: Option<PathBuf>,
    current: Option<Photo>,
    preview: Option<Candidate>,
    operation: Operation,
    ticket: u64,
    error: Option<&'static str>,
    /// Only the song instance changes targets. While an old operation finishes,
    /// there is no current image or preview to display for the new target.
    song_root: Option<PathBuf>,
    song_mode: bool,
    binding: Option<SongBinding>,
    title: Option<String>,
    revision: u64,
    confirm_clear: Option<ClearScope>,
}

struct SongShared(Entity<Backgrounds>);
impl Global for SongShared {}

struct Shared(Entity<Backgrounds>);
impl Global for Shared {}

impl Backgrounds {
    pub fn dismiss_open_preview(cx: &mut App) {
        if let Some(backgrounds) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) {
            backgrounds.update(cx, |backgrounds, cx| backgrounds.dismiss_preview(cx));
        }
        if let Some(songs) = cx.try_global::<SongShared>().map(|shared| shared.0.clone()) {
            songs.update(cx, |songs, cx| songs.bind(None, None, cx));
        }
    }

    /// On macOS closing puts the window away without a window_closed event.
    /// Cancel both previews, but keep the saved photo and its acknowledged binding.
    #[cfg(any(target_os = "macos", test))]
    pub fn dismiss_hidden_previews(cx: &mut App) {
        if let Some(backgrounds) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) {
            backgrounds.update(cx, |backgrounds, cx| backgrounds.dismiss_preview(cx));
        }
        if let Some(songs) = cx.try_global::<SongShared>().map(|shared| shared.0.clone()) {
            songs.update(cx, |songs, cx| songs.dismiss_preview(cx));
        }
    }

    pub fn song_shared(cx: &mut App) -> Entity<Self> {
        if let Some(existing) = cx.try_global::<SongShared>() {
            return existing.0.clone();
        }
        #[cfg(test)]
        let root = None;
        #[cfg(not(test))]
        let root = crate::paths::settings_folder().map(|root| root.join("song-photos"));
        let view = cx.new(|cx| Self::new_song(root, cx));
        cx.set_global(SongShared(view.clone()));
        view
    }

    pub fn shared(cx: &mut App) -> Entity<Self> {
        if let Some(existing) = cx.try_global::<Shared>() {
            return existing.0.clone();
        }
        // A native test must not inspect or modify an installed user's photo.
        #[cfg(test)]
        let path = None;
        #[cfg(not(test))]
        let path = crate::paths::settings_folder().map(|root| root.join("browsing-photo.png"));
        let view = cx.new(|cx| Self::new(path, cx));
        cx.set_global(Shared(view.clone()));
        view
    }

    fn new(path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            path,
            current: None,
            preview: None,
            operation: Operation::Idle,
            ticket: 0,
            error: None,
            song_root: None,
            song_mode: false,
            binding: None,
            title: None,
            revision: 0,
            confirm_clear: None,
        };
        this.load(cx);
        this
    }

    fn new_song(root: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(None, cx);
        this.song_mode = true;
        this.song_root = root;
        this
    }

    pub fn sync_song(
        &mut self,
        state: &Entity<ShellState>,
        player: &Entity<crate::player::Player>,
        cx: &mut Context<Self>,
    ) {
        // Don't clone a media snapshot or queue on every position sample. Compare
        // borrowed IDs/title and only allocate or start a disk job at an identity change.
        let scope = SongBinding::scope(state.read(cx), player.read(cx).acknowledged_song(cx));
        let same = match (self.binding.as_ref(), scope) {
            (None, None) => true,
            (Some(old), Some((profile, track))) => {
                old.profile == profile
                    && old.video.as_deref() == track.map(|track| track.video_id.as_str())
            }
            _ => false,
        };
        let title = scope.and_then(|(_, track)| track.map(|track| track.title.as_str()));
        if same {
            if self.title.as_deref() != title {
                self.title = title.map(str::to_owned);
                cx.notify();
            }
            return;
        }
        let (binding, title) = SongBinding::owned(scope);
        self.bind(binding, title, cx);
    }

    fn bind(
        &mut self,
        binding: Option<SongBinding>,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.binding == binding {
            if self.title != title {
                self.title = title;
                cx.notify();
            }
            return;
        }
        self.binding = binding;
        self.title = title;
        self.revision = self.revision.wrapping_add(1);
        self.confirm_clear = None;
        self.error = None;
        if let Some(current) = self.current.take() {
            current.release(cx);
        }
        if let Some(preview) = self.preview.take() {
            preview.photo.release(cx);
        }
        if self.operation == Operation::Idle {
            self.load_bound(cx);
        }
        cx.notify();
    }

    fn load_bound(&mut self, cx: &mut Context<Self>) {
        self.path = self
            .binding
            .as_ref()
            .and_then(|binding| binding.path(self.song_root.as_ref()?));
        self.load(cx);
    }

    /// All song reads, saves and removals serialize through the same entity.
    /// A late result from an earlier binding is discarded before making GPU images.
    /// If an explicit Apply was already requested, its original path is still correct.
    fn finish(&mut self, revision: u64, cx: &mut Context<Self>) -> bool {
        self.operation = Operation::Idle;
        if revision != self.revision {
            self.load_bound(cx);
            cx.notify();
            return false;
        }
        true
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.path.clone() {
            self.operation = Operation::Loading;
            let revision = self.revision;
            let song = self.song_mode;
            cx.spawn(async move |this, cx| {
                let saved = cx
                    .background_executor()
                    .spawn(async move {
                        if song {
                            load_song(&path)
                        } else {
                            load_derivative(&path)
                        }
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if !this.finish(revision, cx) {
                        return;
                    }
                    match saved {
                        Ok(Some(saved)) => this.current = Some(Candidate::from(saved).photo),
                        Ok(None) => {}
                        Err(error) => {
                            this.error = Some(if lock_error(error) {
                                error
                            } else {
                                "Your saved photo couldn't be read. Choose a new one or Reset."
                            })
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub fn song_title(&self) -> Option<&str> {
        self.title.as_deref()
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn song_action(
        &mut self,
        revision: u64,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if self.song_mode && self.revision == revision {
            action(self, cx);
        }
    }
    pub fn can_choose_song(&self) -> bool {
        self.song_root.is_some()
            && self
                .binding
                .as_ref()
                .is_some_and(|binding| binding.video.is_some())
    }
    pub fn can_clear_profile(&self) -> bool {
        self.can_clear_device() && self.binding.is_some()
    }

    pub fn can_clear_device(&self) -> bool {
        self.song_mode && self.song_root.is_some()
    }

    pub fn clear_confirmed(&self) -> bool {
        self.confirm_clear == Some(ClearScope::Profile)
    }
    pub fn device_clear_confirmed(&self) -> bool {
        self.confirm_clear == Some(ClearScope::Device)
    }

    pub fn confirm_clear_profile(&mut self, yes: bool, cx: &mut Context<Self>) {
        if self.operation != Operation::Idle || !self.can_clear_profile() {
            return;
        }
        self.confirm_clear = yes.then_some(ClearScope::Profile);
        cx.notify();
    }

    pub fn confirm_clear_device(&mut self, yes: bool, cx: &mut Context<Self>) {
        if self.operation != Operation::Idle || !self.can_clear_device() {
            return;
        }
        self.confirm_clear = yes.then_some(ClearScope::Device);
        cx.notify();
    }

    pub fn clear_profile(&mut self, cx: &mut Context<Self>) {
        self.clear_managed(ClearScope::Profile, cx);
    }
    pub fn clear_device(&mut self, cx: &mut Context<Self>) {
        self.clear_managed(ClearScope::Device, cx);
    }

    fn clear_managed(&mut self, scope: ClearScope, cx: &mut Context<Self>) {
        if self.confirm_clear != Some(scope) || self.operation != Operation::Idle || !self.song_mode
        {
            return;
        }
        let Some(root) = self.song_root.as_ref() else {
            return;
        };
        let folder = match scope {
            ClearScope::Profile => {
                let Some(binding) = self.binding.as_ref() else {
                    return;
                };
                binding.folder(root)
            }
            ClearScope::Device => root.clone(),
        };
        self.dismiss_preview(cx);
        self.error = None;
        // A rejected lock must not make the existing photo disappear. Retire it
        // only after a removal could have occurred.
        self.operation = Operation::Clearing;
        let revision = self.revision;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let removed = cx
                .background_executor()
                .spawn(async move {
                    match scope {
                        ClearScope::Profile => clear_song_folder(&folder),
                        ClearScope::Device => clear_song_store(&folder),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let same = this.finish(revision, cx);
                let held = removed
                    .as_ref()
                    .err()
                    .is_some_and(|error| lock_error(error));
                if same && !held {
                    if let Some(old) = this.current.take() {
                        old.release(cx);
                    }
                }
                if let Err(error) = removed {
                    if same || scope == ClearScope::Device {
                        // A device-level failure concerns all profiles, even if the recording
                        // changed while the explicit deletion completed.
                        this.error = Some(if held { error } else { CLEAR_FAILED });
                        if same && !held {
                            this.load_bound(cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // The GPUI shell fixture never uses the installed listener's settings folder.
    // Inject only a generated, in-memory derivative of the already accepted song.
    #[cfg(test)]
    pub(crate) fn seed_test_song_photo(&mut self, cx: &mut Context<Self>) {
        assert!(self.song_mode && self.song_title().is_some());
        assert!(self.current.is_none() && self.path.is_none());
        let dark = RgbaImage::from_pixel(2, 2, image::Rgba([20, 30, 40, 255]));
        let light = RgbaImage::from_pixel(2, 2, image::Rgba([230, 240, 250, 255]));
        self.current = Some(Photo::new(dark, light));
        cx.notify();
    }

    pub fn custom(&self) -> bool {
        self.current.is_some()
    }
    pub fn has_preview(&self) -> bool {
        self.preview.is_some()
    }
    pub fn error(&self) -> Option<&'static str> {
        self.error
    }
    pub fn clear_failed(&self) -> bool {
        self.error == Some(CLEAR_FAILED)
    }
    pub fn storage_unavailable(&self) -> bool {
        self.error.is_some_and(lock_error)
    }

    pub fn can_retry_read(&self) -> bool {
        self.operation == Operation::Idle
            && self.storage_unavailable()
            && self.path.is_some()
            && !self.custom()
            && !self.has_preview()
    }

    /// Retry a deliberate read, without a new timer or background polling loop.
    pub fn retry_read(&mut self, cx: &mut Context<Self>) {
        if !self.can_retry_read() {
            return;
        }
        self.error = None;
        self.load(cx);
        cx.notify();
    }

    pub fn busy(&self) -> Option<&'static str> {
        match self.operation {
            Operation::Idle => None,
            Operation::Loading => Some("Loading photo…"),
            Operation::Choosing => Some("Choosing photo…"),
            Operation::Applying => Some("Saving photo…"),
            Operation::Clearing => Some("Removing photo…"),
        }
    }

    pub fn choose(&mut self, cx: &mut Context<Self>) {
        if self.operation != Operation::Idle || (self.song_mode && !self.can_choose_song()) {
            return;
        }
        self.confirm_clear = None;
        self.ticket = self.ticket.wrapping_add(1);
        let ticket = self.ticket;
        let revision = self.revision;
        let song = self.song_mode;
        self.operation = Operation::Choosing;
        self.error = None;
        cx.notify();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose Photo".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = match selection.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => {
                        let still_wanted = this
                            .update(cx, |this, _| {
                                this.revision == revision
                                    && this.ticket == ticket
                                    && this.operation == Operation::Choosing
                            })
                            .unwrap_or(false);
                        if !still_wanted {
                            let _ = this.update(cx, |this, cx| {
                                if song {
                                    this.finish(revision, cx);
                                    cx.notify();
                                }
                            });
                            return;
                        }
                        cx.background_executor()
                            .spawn(async move {
                                read_bounded(&path)
                                    .and_then(|bytes| prepare(&bytes))
                                    .map(Some)
                            })
                            .await
                    }
                    None => Ok(None),
                },
                Ok(Ok(None)) => Ok(None),
                _ => Err("The photo picker couldn't open. Try again."),
            };
            let _ = this.update(cx, |this, cx| {
                if this.operation != Operation::Choosing
                    || this.ticket != ticket
                    || this.revision != revision
                {
                    if song {
                        this.finish(revision, cx);
                        cx.notify();
                    }
                    return;
                }
                if !this.finish(revision, cx) {
                    return;
                }
                match result {
                    Ok(Some(prepared)) => {
                        if let Some(previous) = this.preview.replace(prepared.into()) {
                            previous.photo.release(cx);
                        }
                    }
                    Ok(None) => {}
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancel a staged image. A read already in flight cannot stage anything afterwards.
    pub fn dismiss_preview(&mut self, cx: &mut Context<Self>) {
        let was_confirming = self.confirm_clear.take().is_some();
        let canceled = self.operation == Operation::Choosing;
        if canceled {
            self.ticket = self.ticket.wrapping_add(1);
            // A song picker remains serialized until its OS dialog closes, even when canceled
            // by a new recording, route or account.
            if !self.song_mode {
                self.operation = Operation::Idle;
            }
        }
        if self.operation != Operation::Idle && !canceled {
            if was_confirming {
                cx.notify();
            }
            return;
        }
        let discarded = self
            .preview
            .take()
            .map(|preview| preview.photo.release(cx))
            .is_some();
        if canceled || discarded || was_confirming {
            cx.notify();
        }
    }

    pub fn apply(&mut self, cx: &mut Context<Self>) {
        if self.operation != Operation::Idle {
            return;
        }
        let Some(preview) = self.preview.as_ref() else {
            return;
        };
        let Some(path) = self.path.clone() else {
            self.error = Some(SAVE_FAILED);
            cx.notify();
            return;
        };
        let bytes = preview.png.clone();
        let revision = self.revision;
        let song = self.song_mode;
        self.operation = Operation::Applying;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    if song {
                        save_song(&path, &bytes)
                    } else {
                        save_derivative(&path, &bytes)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish(revision, cx) {
                    return;
                }
                match saved {
                    Ok(()) => {
                        if let Some(preview) = this.preview.take() {
                            if let Some(previous) = this.current.replace(preview.photo) {
                                previous.release(cx);
                            }
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Return to the existing artwork/solid setting and remove the private derivative.
    /// Leave the active photo alone if its removal fails.
    pub fn builtin(&mut self, state: Entity<ShellState>, artwork: bool, cx: &mut Context<Self>) {
        if !self.song_mode {
            self.remove(Some((state, artwork)), cx);
        }
    }

    pub fn reset_song(&mut self, cx: &mut Context<Self>) {
        if self.song_mode {
            self.remove(None, cx);
        }
    }

    fn remove(&mut self, builtin: Option<(Entity<ShellState>, bool)>, cx: &mut Context<Self>) {
        if self.operation != Operation::Idle {
            return;
        }
        self.dismiss_preview(cx);
        self.error = None;
        let Some(path) = self.path.clone() else {
            if self.current.is_none() {
                if let Some((state, artwork)) = builtin {
                    state.update(cx, |state, cx| {
                        state.set_artwork_background(artwork);
                        cx.notify();
                    });
                }
            } else {
                self.error = Some(REMOVE_FAILED);
            }
            cx.notify();
            return;
        };
        self.operation = Operation::Clearing;
        let song = self.song_mode;
        let revision = self.revision;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let removed = cx
                .background_executor()
                .spawn(async move {
                    if song {
                        remove_song(&path)
                    } else {
                        remove_derivative(&path)
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.finish(revision, cx) {
                    return;
                }
                match removed {
                    Ok(()) => {
                        if let Some(old) = this.current.take() {
                            old.release(cx);
                        }
                        if let Some((state, artwork)) = builtin {
                            state.update(cx, |state, cx| {
                                state.set_artwork_background(artwork);
                                cx.notify();
                            });
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn preview_image(&self, dark: bool) -> Option<Arc<RenderImage>> {
        self.preview
            .as_ref()
            .map(|photo| photo.photo.draw(dark))
            .or_else(|| self.current.as_ref().map(|photo| photo.draw(dark)))
    }

    pub fn layer(&self, theme: &Theme, cx: &App) -> Option<AnyElement> {
        if solid_for_accessibility(theme) {
            return None;
        }
        let photo = self.current.as_ref()?.draw(theme.dark);
        Some(
            crate::preferences::Preferences::get(cx)
                .photo_framing
                .layer(photo, theme),
        )
    }
}

/// Only browsing surfaces, never Settings, full/mini player or an album/artist/playlist's
/// own artwork treatment, including while that artwork is loading.
pub fn browsing_route(route: &str) -> bool {
    match Place::parse(route) {
        Some(Place::Route(Route::Settings)) | None => false,
        Some(Place::Entity {
            entity:
                EntityReference::Album(_) | EntityReference::Artist(_) | EntityReference::Playlist(_),
            ..
        }) => false,
        _ => true,
    }
}

pub fn solid_for_accessibility(theme: &Theme) -> bool {
    theme.performance || theme.reduce_transparency || theme.increase_contrast
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn png(image: RgbaImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn synthetic_profile(label: &str) -> Uuid {
        let digest = Sha256::digest(label.as_bytes());
        Uuid::from_bytes(digest[..16].try_into().unwrap())
    }

    fn song_binding(profile: &str, video: &str) -> SongBinding {
        SongBinding {
            profile: Some(synthetic_profile(profile)),
            video: Some(video.into()),
        }
    }

    #[test]
    fn photo_framing_preserves_the_whole_picture_or_fills_without_stretching() {
        use gpui::{point, px, size, Bounds, DevicePixels};

        let frame = Bounds::new(point(px(10.), px(30.)), size(px(200.), px(100.)));
        let photo = |width, height| size(DevicePixels(width), DevicePixels(height));
        for (pixels, fit, fill) in [
            (
                photo(100, 200),
                Bounds::new(point(px(85.), px(30.)), size(px(50.), px(100.))),
                Bounds::new(point(px(10.), px(-120.)), size(px(200.), px(400.))),
            ),
            (
                photo(400, 100),
                Bounds::new(point(px(10.), px(55.)), size(px(200.), px(50.))),
                Bounds::new(point(px(-90.), px(30.)), size(px(400.), px(100.))),
            ),
            (photo(200, 100), frame, frame),
        ] {
            assert_eq!(
                PhotoFraming::Fit.object_fit().get_bounds(frame, pixels),
                fit
            );
            assert_eq!(
                PhotoFraming::Fill.object_fit().get_bounds(frame, pixels),
                fill
            );
        }
    }

    #[test]
    fn photo_profile_identity_is_canonical_and_not_guest_or_nil() {
        let id = synthetic_profile("synthetic-webview-id");
        assert_eq!(canonical_photo_profile(&id.to_string()), Some(id));
        assert!(canonical_photo_profile(&id.to_string().to_uppercase()).is_none());
        assert!(canonical_photo_profile(&id.simple().to_string()).is_none());
        assert!(canonical_photo_profile(&GUEST_PROFILE_ID.to_string()).is_none());
        assert!(canonical_photo_profile(&Uuid::nil().to_string()).is_none());
    }

    #[test]
    fn personal_song_photo_requires_acknowledged_profile_and_recording() {
        use goosic_protocol::{AccountSummary, AccountsSnapshot, PlaybackState};
        let mut state = ShellState::default();
        let track = Track {
            id: "synthetic-entry".into(),
            title: "Quiet Harbor".into(),
            subtitle: String::new(),
            artist: "Example Artist".into(),
            artist_id: None,
            album: "Example Album".into(),
            album_id: None,
            duration: "2:40".into(),
            video_id: "synthetic-recording".into(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        };
        let binding = |state: &ShellState, track: Option<&Track>| {
            let (binding, title) = SongBinding::owned(SongBinding::scope(state, track));
            binding.map(|binding| (binding, title))
        };
        assert!(binding(&state, Some(&track)).is_none());
        state.accounts = Some(AccountsSnapshot::default());
        assert!(binding(&state, Some(&track)).is_none()); // host not ready
        state.hear(goosic_gpui::web_host::protocol::Event::Ready {
            engine: goosic_gpui::web_host::protocol::Engine::WKWebView,
        });
        state.take_orders();
        assert!(binding(&state, Some(&track)).unwrap().0.video.is_none());
        state.player = Some(PlaybackState {
            account_id: None,
            owner: Owner::OfficialWebView,
            generation: 1,
            sample_sequence: 1,
        });
        let (guest, title) = binding(&state, Some(&track)).unwrap();
        assert_eq!(guest.video.as_deref(), Some("synthetic-recording"));
        assert_eq!(title.as_deref(), Some("Quiet Harbor"));
        let slot = synthetic_profile("synthetic-slot").to_string();
        state.accounts = Some(AccountsSnapshot {
            active_account_id: Some(slot.clone()),
            epoch: 2,
            accounts: vec![AccountSummary {
                id: slot.clone(),
                webkit_profile_id: synthetic_profile("example-profile").to_string(),
                display_name: "Example".into(),
                email: None,
                channel: None,
                avatar_url: None,
            }],
        });
        // A formerly acknowledged guest song cannot be claimed by the new account.
        assert!(binding(&state, Some(&track)).unwrap().0.video.is_none());
        state.player.as_mut().unwrap().account_id = Some(slot.clone());
        let (signed_in, _) = binding(&state, Some(&track)).unwrap();
        let root = Path::new("/synthetic-song-photos");
        let own = signed_in.path(root).unwrap();
        assert_ne!(guest.path(root), Some(own.clone()));
        assert_eq!(
            own,
            song_binding("example-profile", "synthetic-recording")
                .path(root)
                .unwrap()
        );
        assert_ne!(
            own,
            song_binding("example-profile", "synthetic-other")
                .path(root)
                .unwrap()
        );
        assert_ne!(
            own,
            song_binding("other-profile", "synthetic-recording")
                .path(root)
                .unwrap()
        );
        assert!(!own.to_string_lossy().contains("example-profile"));
        assert!(!own.to_string_lossy().contains("synthetic-recording"));
        // Reauthentication can keep the account slot while replacing the actual host
        // profile. The service clears the accepted sample at that boundary.
        state.accounts.as_mut().unwrap().accounts[0].webkit_profile_id =
            synthetic_profile("renewed-profile").to_string();
        state.player = None;
        let renewed_pending = binding(&state, Some(&track)).unwrap().0;
        assert!(renewed_pending.video.is_none());
        assert_ne!(signed_in.folder(root), renewed_pending.folder(root));
        state.player = Some(PlaybackState {
            account_id: Some(slot),
            owner: Owner::OfficialWebView,
            generation: 2,
            sample_sequence: 1,
        });
        let (renewed, _) = binding(&state, Some(&track)).unwrap();
        assert_ne!(renewed.path(root), Some(own));
        assert_eq!(
            renewed.path(root),
            song_binding("renewed-profile", "synthetic-recording").path(root)
        );
        state.advertisement = true;
        assert!(binding(&state, Some(&track)).unwrap().0.video.is_none());
        state.advertisement = false;
        assert!(binding(&state, None).unwrap().0.video.is_none());
        state.session_expired = true;
        assert!(binding(&state, Some(&track)).is_none());
        state.session_expired = false;
        state.accounts_failed = true;
        assert!(binding(&state, Some(&track)).is_none());
        state.accounts_failed = false;
        state.host_gone();
        assert!(binding(&state, Some(&track)).is_none());
    }

    #[test]
    fn personal_song_photo_storage_is_profile_scoped_and_bounded() {
        let temp =
            std::env::temp_dir().join(format!("goosic-song-photos-cap-{}", uuid::Uuid::new_v4()));
        let root = temp.join("song-photos");
        let prepared =
            prepare(&png(RgbaImage::from_pixel(2, 2, Rgba([30, 50, 180, 255])))).unwrap();
        for n in 0..MAX_SONG_PHOTOS {
            save_song(
                &song_binding("a", &format!("track-{n}"))
                    .path(&root)
                    .unwrap(),
                &prepared.png,
            )
            .unwrap();
        }
        let extra = song_binding("a", "overflow").path(&root).unwrap();
        assert_eq!(save_song(&extra, &prepared.png), Err(SONG_LIMIT));
        assert!(!extra.exists());
        let first = song_binding("a", "track-0").path(&root).unwrap();
        save_song(&first, &prepared.png).unwrap(); // replacement does not require a free slot
        let other = song_binding("b", "track-0").path(&root).unwrap();
        save_song(&other, &prepared.png).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&root, other.parent().unwrap()] {
                assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
            }
            assert_eq!(
                fs::metadata(&other).unwrap().permissions().mode() & 0o077,
                0
            );
        }

        let original = first.parent().unwrap().join("original-user-file.txt");
        fs::write(&original, b"not a managed derivative").unwrap();
        remove_song(&first).unwrap();
        save_song(&extra, &prepared.png).unwrap();
        clear_song_folder(extra.parent().unwrap()).unwrap();
        assert!(load_song(&extra).unwrap().is_none());
        assert!(load_song(&other).unwrap().is_some());
        assert!(original.exists());
        let large = song_binding("b", "large").path(&root).unwrap();
        File::create(&large)
            .unwrap()
            .set_len(MAX_SONG_BYTES)
            .unwrap();
        let new = song_binding("b", "small").path(&root).unwrap();
        assert_eq!(save_song(&new, &prepared.png), Err(SONG_LIMIT));
        assert!(!new.exists());
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn personal_song_photo_does_not_follow_a_profile_directory_link() {
        use std::os::unix::fs::symlink;
        let temp =
            std::env::temp_dir().join(format!("goosic-song-photos-link-{}", uuid::Uuid::new_v4()));
        let root = temp.join("song-photos");
        let real = temp.join("unrelated-folder");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&real).unwrap();
        let path = song_binding("a", "synthetic").path(&root).unwrap();
        symlink(&real, path.parent().unwrap()).unwrap();
        assert_eq!(save_song(&path, b"not a readable photo"), Err(SAVE_FAILED));
        assert!(load_song(&path).is_err());
        assert_eq!(
            clear_song_folder(path.parent().unwrap()),
            Err(REMOVE_FAILED)
        );
        assert!(fs::read_dir(&real).unwrap().next().is_none());
        fs::remove_dir_all(temp).unwrap();
    }

    fn device_song_test_root(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "goosic-song-store-{name}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn device_song_clear_removes_managed_copies_only_including_former_profiles() {
        let temp = device_song_test_root("clear");
        let root = temp.join("song-photos");
        assert!(clear_song_store(&root).is_ok());
        let active = root.join("a".repeat(64));
        let former = root.join("b".repeat(64));
        let guest = root.join("c".repeat(64));
        let unrelated = root.join("user-owned-folder");
        for folder in [&active, &former, &guest, &unrelated] {
            fs::create_dir_all(folder).unwrap();
            fs::write(
                folder.join(format!("{}.png", "f".repeat(64))),
                b"synthetic copy",
            )
            .unwrap();
        }
        let stage = former.join(format!("{}.partial", "e".repeat(64)));
        fs::write(&stage, b"interrupted synthetic copy").unwrap();
        let untouched = active.join("original.png");
        fs::write(&untouched, b"synthetic original").unwrap();
        let general = temp.join("browsing-photo.png");
        fs::write(&general, b"synthetic browsing photo").unwrap();
        let unknown = unrelated.join(format!("{}.png", "f".repeat(64)));
        assert!(clear_song_store(&root).is_ok());
        for folder in [&active, &former, &guest] {
            assert!(!folder.join(format!("{}.png", "f".repeat(64))).exists());
        }
        assert!(!stage.exists());
        assert_eq!(fs::read(&untouched).unwrap(), b"synthetic original");
        assert_eq!(fs::read(&general).unwrap(), b"synthetic browsing photo");
        assert_eq!(fs::read(&unknown).unwrap(), b"synthetic copy");
        assert!(clear_song_store(&root).is_ok()); // idempotent
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn device_song_clear_refuses_link_targets_and_reports_partial_failure() {
        use std::os::unix::fs::symlink;
        let temp = device_song_test_root("linked");
        let root = temp.join("song-photos");
        let safe = root.join("a".repeat(64));
        let outside = temp.join("outside-root");
        fs::create_dir_all(&safe).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let target = outside.join(format!("{}.png", "f".repeat(64)));
        let copy = safe.join(format!("{}.png", "f".repeat(64)));
        fs::write(&target, b"outside original").unwrap();
        fs::write(&copy, b"safe copy").unwrap();
        let linked = root.join("b".repeat(64));
        symlink(&outside, &linked).unwrap();
        assert_eq!(clear_song_store(&root), Err(CLEAR_FAILED));
        assert!(!copy.exists());
        assert_eq!(fs::read(&target).unwrap(), b"outside original");
        assert!(fs::symlink_metadata(&linked)
            .unwrap()
            .file_type()
            .is_symlink());
        let second_settings = temp.join("second-settings");
        fs::create_dir_all(&second_settings).unwrap();
        let link_root = second_settings.join("song-photos");
        symlink(&outside, &link_root).unwrap();
        assert_eq!(clear_song_store(&link_root), Err(CLEAR_FAILED));
        assert_eq!(fs::read(&target).unwrap(), b"outside original");
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn a_second_photo_store_holder_cannot_read_write_reset_or_clear_staged_bytes() {
        let temp = device_song_test_root("lock-contention");
        let root = temp.join("song-photos");
        let song = song_binding("a", "synthetic").path(&root).unwrap();
        let global = temp.join("browsing-photo.png");
        let original = temp.join("original-synthetic.png");
        let prepared = prepare(&png(RgbaImage::from_pixel(2, 2, Rgba([25, 40, 60, 255])))).unwrap();
        fs::create_dir_all(&temp).unwrap();
        fs::write(&original, &prepared.png).unwrap();
        save_derivative(&global, &prepared.png).unwrap();
        save_song(&song, &prepared.png).unwrap();
        let lock = photo_store_lock(&temp).unwrap();
        // Simulate the first process between stage creation and atomic replacement.
        fs::write(stage_path(&global), b"first global stage").unwrap();
        fs::write(stage_path(&song), b"first song stage").unwrap();
        assert!(matches!(photo_store_lock(&temp), Err(PHOTO_BUSY)));
        assert!(matches!(load_derivative(&global), Err(PHOTO_BUSY)));
        assert_eq!(save_derivative(&global, &prepared.png), Err(PHOTO_BUSY));
        assert_eq!(remove_derivative(&global), Err(PHOTO_BUSY));
        assert!(matches!(load_song(&song), Err(PHOTO_BUSY)));
        assert_eq!(save_song(&song, &prepared.png), Err(PHOTO_BUSY));
        assert_eq!(remove_song(&song), Err(PHOTO_BUSY));
        assert_eq!(clear_song_folder(song.parent().unwrap()), Err(PHOTO_BUSY));
        assert_eq!(clear_song_store(&root), Err(PHOTO_BUSY));
        assert_eq!(
            fs::read(stage_path(&global)).unwrap(),
            b"first global stage"
        );
        assert_eq!(fs::read(stage_path(&song)).unwrap(), b"first song stage");
        assert_eq!(fs::read(&global).unwrap(), prepared.png);
        assert_eq!(fs::read(&song).unwrap(), prepared.png);
        drop(lock);
        // A later deliberate attempt cleans up the abandoned stages and succeeds.
        assert!(load_derivative(&global).unwrap().is_some());
        assert!(load_song(&song).unwrap().is_some());
        assert!(!stage_path(&global).exists() && !stage_path(&song).exists());
        clear_song_store(&root).unwrap();
        assert!(!song.exists() && global.exists());
        assert_eq!(fs::read(&original).unwrap(), prepared.png);
        assert_eq!(fs::metadata(temp.join(PHOTO_LOCK)).unwrap().len(), 0);
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn photo_store_unlocks_while_a_duplicate_descriptor_remains_open() {
        let temp = device_song_test_root("lock-duplicate");
        let lock = photo_store_lock(&temp).unwrap();
        // A duplicate models an inherited descriptor without forking a process
        // from the multithreaded test runner. It may outlive the actual operation.
        let other_handle = lock.0.try_clone().unwrap();
        assert!(matches!(photo_store_lock(&temp), Err(PHOTO_BUSY)));
        drop(lock);

        // Closing a File alone is insufficient. The new lock must succeed even
        // while the old descriptor is open, and the next failed attempt must not
        // release the new holder's independently acquired lock.
        let next = photo_store_lock(&temp).unwrap();
        assert!(matches!(photo_store_lock(&temp), Err(PHOTO_BUSY)));
        drop(other_handle);
        assert!(matches!(photo_store_lock(&temp), Err(PHOTO_BUSY)));
        drop(next);
        assert!(photo_store_lock(&temp).is_ok());
        assert_eq!(fs::metadata(temp.join(PHOTO_LOCK)).unwrap().len(), 0);
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn an_unrelated_nonempty_lock_file_is_never_truncated() {
        let temp = device_song_test_root("lock-nonempty");
        fs::create_dir_all(&temp).unwrap();
        let path = temp.join(PHOTO_LOCK);
        fs::write(&path, b"unrelated").unwrap();
        assert!(matches!(photo_store_lock(&temp), Err(PHOTO_LOCK_FAILED)));
        assert_eq!(fs::read(&path).unwrap(), b"unrelated");
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_fifo_at_the_lock_path_is_never_followed_or_blocked_on() {
        use std::os::unix::fs::symlink;
        let temp = device_song_test_root("lock-link");
        fs::create_dir_all(&temp).unwrap();
        let original = temp.join("untouched");
        fs::write(&original, b"outside").unwrap();
        let path = temp.join(PHOTO_LOCK);
        symlink(&original, &path).unwrap();
        assert!(matches!(photo_store_lock(&temp), Err(PHOTO_LOCK_FAILED)));
        assert_eq!(fs::read(&original).unwrap(), b"outside");
        assert!(fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink());
        // Only the temporary test fixture unlinks its synthetic lock path.
        fs::remove_file(&path).unwrap();
        let result = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(result.success());
        assert!(matches!(photo_store_lock(&temp), Err(PHOTO_LOCK_FAILED)));
        fs::remove_dir_all(temp).unwrap();
    }

    #[gpui::test]
    fn hidden_main_cancels_both_photo_previews(cx: &mut gpui::TestAppContext) {
        let (global, songs) =
            cx.update(|cx| (Backgrounds::shared(cx), Backgrounds::song_shared(cx)));
        for editor in [&global, &songs] {
            let prepared =
                prepare(&png(RgbaImage::from_pixel(2, 2, Rgba([15, 80, 40, 255])))).unwrap();
            editor.update(cx, |photos, cx| {
                photos.preview = Some(prepared.into());
                cx.notify();
            });
        }
        cx.update(Backgrounds::dismiss_hidden_previews);
        for editor in [&global, &songs] {
            editor.read_with(cx, |photos, _| {
                assert!(!photos.has_preview() && !photos.custom());
            });
        }
    }

    #[gpui::test]
    fn personal_song_photo_switch_serializes_save_and_never_uses_stale_preview(
        cx: &mut gpui::TestAppContext,
    ) {
        let temp =
            std::env::temp_dir().join(format!("goosic-song-photos-ui-{}", uuid::Uuid::new_v4()));
        let root = temp.join("song-photos");
        let a = song_binding("a", "recording-one");
        let b = song_binding("a", "recording-two");
        let c = song_binding("b", "recording-one");
        let path_a = a.path(&root).unwrap();
        let path_b = b.path(&root).unwrap();
        let path_c = c.path(&root).unwrap();
        let photos = cx.update(|cx| cx.new(|cx| Backgrounds::new_song(Some(root.clone()), cx)));
        let stage = |photos: &Entity<Backgrounds>, cx: &mut gpui::TestAppContext| {
            let prepared =
                prepare(&png(RgbaImage::from_pixel(2, 2, Rgba([11, 20, 80, 255])))).unwrap();
            photos.update(cx, |photos, cx| {
                photos.preview = Some(prepared.into());
                cx.notify();
            });
        };
        photos.update(cx, |photos, cx| {
            photos.bind(Some(a.clone()), Some("One".into()), cx)
        });
        cx.run_until_parked();
        stage(&photos, cx);
        let old_revision = photos.read_with(cx, |photos, _| photos.revision());
        photos.update(cx, |photos, cx| {
            photos.apply(cx);
            photos.bind(Some(b.clone()), Some("Two".into()), cx);
            assert!(!photos.custom() && !photos.has_preview());
        });
        cx.run_until_parked();
        assert!(path_a.exists() && !path_b.exists());
        stage(&photos, cx);
        photos.update(cx, |photos, cx| {
            photos.song_action(old_revision, cx, Backgrounds::apply)
        });
        cx.run_until_parked();
        assert!(!path_b.exists()); // a stale control from One cannot apply Two's preview
        photos.update(cx, |photos, cx| {
            photos.bind(Some(c.clone()), Some("One".into()), cx)
        });
        cx.run_until_parked();
        photos.read_with(cx, |photos, _| {
            assert!(!photos.custom() && !photos.has_preview())
        });
        stage(&photos, cx);
        photos.update(cx, |photos, cx| photos.apply(cx));
        cx.run_until_parked();
        assert!(path_c.exists());
        photos.update(cx, |photos, cx| {
            photos.bind(Some(a), Some("One".into()), cx)
        });
        cx.run_until_parked();
        photos.read_with(cx, |photos, _| assert!(photos.custom()));
        photos.update(cx, |photos, cx| photos.clear_profile(cx)); // no confirmation: no change
        cx.run_until_parked();
        assert!(path_a.exists());
        photos.update(cx, |photos, cx| {
            photos.confirm_clear_profile(true, cx);
            photos.clear_profile(cx);
        });
        cx.run_until_parked();
        assert!(!path_a.exists() && path_c.exists());
        photos.read_with(cx, |photos, _| assert!(!photos.custom()));
        photos.update(cx, |photos, cx| {
            photos.bind(Some(c), Some("One".into()), cx)
        });
        cx.run_until_parked();
        photos.read_with(cx, |photos, _| assert!(photos.custom()));
        photos.update(cx, |photos, cx| photos.reset_song(cx));
        cx.run_until_parked();
        assert!(!path_c.exists());
        // Simulate two derivatives left by previously forgotten accounts. No known
        // profile is needed to explicitly remove all personal copies.
        let derivative =
            prepare(&png(RgbaImage::from_pixel(2, 2, Rgba([31, 48, 79, 255])))).unwrap();
        save_song(&path_a, &derivative.png).unwrap();
        save_song(&path_c, &derivative.png).unwrap();
        photos.update(cx, |photos, cx| photos.bind(None, None, cx));
        cx.run_until_parked();
        photos.update(cx, |photos, cx| {
            assert!(photos.can_clear_device() && !photos.can_clear_profile());
            photos.clear_device(cx); // no confirmation
            photos.confirm_clear_device(true, cx);
            photos.dismiss_preview(cx); // leaving Settings canceled the confirmation
            photos.clear_device(cx);
        });
        cx.run_until_parked();
        assert!(path_a.exists() && path_c.exists());
        photos.update(cx, |photos, cx| {
            photos.confirm_clear_device(true, cx);
            photos.clear_device(cx);
        });
        cx.run_until_parked();
        assert!(!path_a.exists() && !path_c.exists());
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn background_photo_is_bounded_opaque_and_color_limited() {
        let source = RgbaImage::from_fn(2000, 1400, |x, y| {
            if x == y {
                Rgba([255, 64, 1, 0])
            } else if x < 1000 {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([0, 0, 0, 255])
            }
        });
        let prepared = prepare(&png(source)).unwrap();
        let clean = image::load_from_memory(&prepared.png).unwrap().to_rgba8();
        assert!(clean.width() <= OUT_WIDTH && clean.height() <= OUT_HEIGHT);
        assert!(clean.pixels().all(|p| p.0[3] == 255));
        assert!(prepared
            .dark
            .pixels()
            .all(|p| p.0[..3].iter().all(|v| *v <= DARK_MAX as u8)));
        assert!(prepared
            .light
            .pixels()
            .all(|p| p.0[..3].iter().all(|v| *v >= LIGHT_MIN as u8)));
        assert!(!animated_png(&prepared.png));
    }

    #[test]
    fn background_rejects_invalid_and_non_still_formats_before_decoding() {
        assert!(prepare(b"not an image").is_err());
        assert!(prepare(b"GIF89a").is_err());
        assert!(prepare(&vec![0; (MAX_FILE + 1) as usize]).is_err());
        let mut apng = b"\x89PNG\r\n\x1a\n".to_vec();
        apng.extend_from_slice(&[
            0, 0, 0, 8, b'a', b'c', b'T', b'L', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]);
        assert!(animated_png(&apng));
        assert!(prepare(&apng).is_err());
    }

    #[test]
    fn background_strip_metadata_and_transparent_pixels_without_upscaling() {
        let transparent = RgbaImage::from_pixel(1, 1, Rgba([251, 0, 0, 0]));
        let mut source = png(transparent);
        // A valid private tEXt chunk before IEND. Its bytes must not reach the derivative.
        let marker = b"Comment\0PRIVATE-SYNTHETIC-MARKER";
        let mut chunk = (marker.len() as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(b"tEXt");
        chunk.extend_from_slice(marker);
        let mut crc = !0u32;
        for &byte in &chunk[4..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
            }
        }
        chunk.extend_from_slice(&(!crc).to_be_bytes());
        source.splice(source.len() - 12..source.len() - 12, chunk);
        let prepared = prepare(&source).unwrap();
        assert!(!prepared
            .png
            .windows(marker.len())
            .any(|window| window == marker));
        let image = image::load_from_memory(&prepared.png).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (1, 1));
        assert_eq!(*image.get_pixel(0, 0), Rgba([128, 128, 128, 255]));
    }

    #[test]
    fn background_baked_pixels_meet_secondary_text_contrast_on_the_canvas() {
        fn luminance(color: [u8; 3]) -> f64 {
            let linear = |v: u8| {
                let s = f64::from(v) / 255.;
                if s <= 0.04045 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
        }
        let ratio = |a, b| {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        assert!(ratio([DARK_MAX as u8; 3], [158, 158, 167]) >= 4.5);
        assert!(ratio([LIGHT_MIN as u8; 3], [92, 92, 102]) >= 4.5);
    }

    #[test]
    fn background_derivative_is_the_only_saved_photo_and_reset_removes_it() {
        let folder =
            std::env::temp_dir().join(format!("goosic-background-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("browsing-photo.png");
        assert!(load_derivative(&path).unwrap().is_none());
        let first = prepare(&png(RgbaImage::from_pixel(4, 3, Rgba([240, 0, 10, 255])))).unwrap();
        save_derivative(&path, &first.png).unwrap();
        assert!(load_derivative(&path).unwrap().is_some());
        let second = prepare(&png(RgbaImage::from_pixel(5, 3, Rgba([0, 10, 240, 255])))).unwrap();
        save_derivative(&path, &second.png).unwrap();
        assert_eq!(fs::read(&path).unwrap(), second.png);
        assert!(!stage_path(&path).exists());
        fs::write(stage_path(&path), b"interrupted").unwrap();
        assert!(load_derivative(&path).unwrap().is_some());
        assert!(!stage_path(&path).exists());
        remove_derivative(&path).unwrap();
        assert!(!path.exists());
        assert!(load_derivative(&path).unwrap().is_none());
        assert_eq!(fs::metadata(folder.join(PHOTO_LOCK)).unwrap().len(), 0);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[gpui::test]
    fn background_preview_cancel_apply_and_reset_are_explicit(cx: &mut gpui::TestAppContext) {
        let folder =
            std::env::temp_dir().join(format!("goosic-background-ui-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("browsing-photo.png");
        let view = cx.update(|cx| cx.new(|cx| Backgrounds::new(None, cx)));
        let state = cx.update(|cx| cx.new(|_| ShellState::default()));
        view.update(cx, |room, _| room.path = Some(path.clone()));
        let stage = |color, cx: &mut gpui::TestAppContext| {
            let prepared = prepare(&png(RgbaImage::from_pixel(2, 2, Rgba(color)))).unwrap();
            view.update(cx, |room, cx| {
                room.preview = Some(prepared.into());
                cx.notify();
            });
        };
        stage([255, 10, 30, 255], cx);
        assert!(!path.exists());
        view.read_with(cx, |room, _| {
            assert!(room.has_preview());
            assert!(!room.custom());
        });
        view.update(cx, |room, cx| room.dismiss_preview(cx));
        assert!(!path.exists());
        view.read_with(cx, |room, _| assert!(!room.has_preview()));
        stage([10, 220, 30, 255], cx);
        view.update(cx, |room, cx| room.apply(cx));
        cx.run_until_parked();
        let applied = fs::read(&path).unwrap();
        view.read_with(cx, |room, _| {
            assert!(room.custom());
            assert!(!room.has_preview());
            assert!(room.busy().is_none());
        });
        stage([10, 30, 220, 255], cx);
        view.update(cx, |room, cx| room.dismiss_preview(cx));
        assert_eq!(fs::read(&path).unwrap(), applied);
        view.update(cx, |room, cx| room.builtin(state.clone(), true, cx));
        cx.run_until_parked();
        view.read_with(cx, |room, _| assert!(!room.custom()));
        assert!(!path.exists());
        assert_eq!(fs::metadata(folder.join(PHOTO_LOCK)).unwrap().len(), 0);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn background_photos_never_replace_the_details_and_accessibility_can_hide_them() {
        assert!(browsing_route("home") && browsing_route("search") && browsing_route("library"));
        assert!(!browsing_route("settings"));
        for entity in [
            EntityReference::Album("a".into()),
            EntityReference::Playlist("p".into()),
            EntityReference::Artist("r".into()),
        ] {
            assert!(!browsing_route(
                &Place::Entity {
                    entity,
                    title: String::new()
                }
                .key()
            ));
        }
        let mut theme = Theme::new(true);
        assert!(!solid_for_accessibility(&theme));
        theme.performance = true;
        assert!(solid_for_accessibility(&theme));
        theme.performance = false;
        theme.reduce_transparency = true;
        assert!(solid_for_accessibility(&theme));
        theme.reduce_transparency = false;
        theme.increase_contrast = true;
        assert!(solid_for_accessibility(&theme));
    }
}

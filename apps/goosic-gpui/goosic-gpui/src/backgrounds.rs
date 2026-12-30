//! The listener's own photo behind the pages they browse. The picture they choose or drop is
//! decoded once, bounded, flattened and re-encoded before it is saved. No original path, metadata
//! or network resource is kept. The page shows it at once; the bar over the page adjusts it there.

use std::{
    cell::RefCell,
    fs::{self, File, OpenOptions},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use goosic_gpui::state::Place;
use goosic_gpui_kit::Theme;
use goosic_shell_support::navigation::{EntityReference, Route};
use gpui::{
    div, img, prelude::*, AnyElement, App, Context, Entity, Global, Hsla, ObjectFit,
    PathPromptOptions, RenderImage, Rgba, TextShade,
};
use image::{
    imageops::FilterType, DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage,
};
use serde::{Deserialize, Serialize};

const MAX_FILE: u64 = 20 * 1024 * 1024;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_EDGE: u32 = 8192;
/// The saved picture's longer side, enough for a large window and never over `MAX_FILE`.
const OUT_EDGE: u32 = 2560;
/// How bright the brightest parts of a photo may stay under its first dimming, out of 255. White
/// text, and the quieter text over a photo, both keep a contrast of 4.5 on it.
const CALM: f32 = 96.;
/// The least and the most a photo is dimmed before the listener moves the slider.
const FIRST_DIM: (f32, f32) = (0.2, 0.75);
/// The slider's far end leaves a little of the photo to see.
pub const MOST_DIM: f32 = 0.9;

/// How far the slider's far end blurs a photo, in parts of its longer side. There only its light and
/// its colours are left.
const MOST_BLUR: f32 = 0.035;
/// A blurred photo holds no detail, so it is made small enough for the blur to be this many of its
/// own pixels wide.
const BLUR_PIXELS: f32 = 8.;

/// How the listener's own photo fits a browsing surface. This does not apply to any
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

    fn layer(self, image: Arc<RenderImage>, dim: f32) -> AnyElement {
        let whole = || div().absolute().top_0().left_0().size_full();
        whole()
            .overflow_hidden()
            .bg(gpui::black())
            .child(img(image).size_full().object_fit(self.object_fit()))
            .child(whole().bg(gpui::black().opacity(dim)))
            .into_any_element()
    }

    /// The same as [`Self::layer`], again over what has scrolled under the title bar.
    fn veil(
        self,
        image: Arc<RenderImage>,
        dim: f32,
        scrolled: gpui::Pixels,
        size: gpui::Size<gpui::Pixels>,
    ) -> Option<AnyElement> {
        let black = || div().size_full().bg(gpui::black()).into_any_element();
        let photo = || {
            img(image.clone())
                .size_full()
                .object_fit(self.object_fit())
                .into_any_element()
        };
        crate::veil::veil(scrolled, size, &[(1., &black), (1., &photo), (dim, &black)])
    }
}

type PhotoResult<T> = Result<T, &'static str>;
const INVALID_IMAGE: &str = "Choose a still JPEG or PNG, up to 20 MB and 24 megapixels.";
const SAVE_FAILED: &str = "The photo couldn't be saved. Your background wasn't changed.";
const REMOVE_FAILED: &str = "The saved photo couldn't be removed. Try again.";
const PHOTO_BUSY: &str = "Another Goosic copy is using photo storage. Try again after it finishes.";
const PHOTO_LOCK_FAILED: &str =
    "Photo storage couldn't be opened safely. Check the settings folder.";
const PHOTO_LOCK: &str = ".photo-store.lock";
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

/// 0.5 let each song have a photo of its own, copied into two levels of hashed names under
/// `song-photos`. Nothing can show or remove those copies any more, so they are deleted. Only
/// Goosic's own names are touched: no link is followed, and any other file or folder stays.
fn forget_song_photos(settings: &Path) -> PhotoResult<()> {
    let root = settings.join("song-photos");
    let plain_folder = |path: &Path| {
        fs::symlink_metadata(path)
            .is_ok_and(|found| found.file_type().is_dir() && managed_plain(&found))
    };
    if !plain_folder(&root) {
        return Ok(());
    }
    let _lock = photo_store_lock(settings)?;
    for folder in fs::read_dir(&root).map_err(|_| REMOVE_FAILED)?.flatten() {
        let named = folder.file_name().to_str().is_some_and(managed_digest);
        if !named || !plain_folder(&folder.path()) {
            continue;
        }
        for file in fs::read_dir(folder.path()).into_iter().flatten().flatten() {
            let plain = file
                .metadata()
                .is_ok_and(|found| found.file_type().is_file() && managed_plain(&found));
            if plain && managed_song_file(&file.path()) {
                remove_if_present(&file.path()).map_err(|_| REMOVE_FAILED)?;
            }
        }
        // Refused while anything else is in it.
        let _ = fs::remove_dir(folder.path());
    }
    let _ = fs::remove_dir(&root);
    Ok(())
}

struct Prepared {
    /// In the BGRA order GPUI draws.
    bgra: RgbaImage,
    png: Vec<u8>,
    dim: f32,
    tint: [f32; 3],
    parts: Vec<[f32; 3]>,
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

/// How far to dim a photo so its brightest tenth stays calm behind text, and its average colour,
/// both from a small copy.
/// How many parts a photo is told apart in, across and down, for the words that lie on it.
const PARTS: (u32, u32) = (32, 20);

/// The brightest colour in each part of a photo, leaving out what is too small to hide a letter.
fn parts(photo: &RgbaImage) -> Vec<[f32; 3]> {
    const FINER: u32 = 3;
    let (width, height) = (PARTS.0 * FINER, PARTS.1 * FINER);
    let small = image::imageops::resize(photo, width, height, image::imageops::Triangle);
    let light = |p: &[f32; 3]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    (0..PARTS.0 * PARTS.1)
        .filter_map(|part| {
            let (x, y) = (part % PARTS.0 * FINER, part / PARTS.0 * FINER);
            (0..FINER * FINER)
                .map(|at| small.get_pixel(x + at % FINER, y + at / FINER))
                .map(|p| [0, 1, 2].map(|c| f32::from(p.0[c]) / 255.))
                .max_by(|a, b| light(a).total_cmp(&light(b)))
        })
        .collect()
}

fn reading(photo: &RgbaImage) -> (f32, [f32; 3]) {
    let small = image::imageops::thumbnail(photo, 64.min(photo.width()), 64.min(photo.height()));
    let mut light: Vec<f32> = small
        .pixels()
        .map(|p| {
            let [r, g, b, _] = p.0.map(f32::from);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        })
        .collect();
    light.sort_by(f32::total_cmp);
    let bright = light[(light.len() - 1) * 9 / 10].max(1.);
    let count = light.len() as f32;
    let tint =
        [0, 1, 2].map(|c| small.pixels().map(|p| f32::from(p.0[c])).sum::<f32>() / count / 255.);
    let dim = (1. - CALM / bright).clamp(FIRST_DIM.0, FIRST_DIM.1);
    (dim, tint)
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
    let mut photo = if image.width() > OUT_EDGE || image.height() > OUT_EDGE {
        image
            .resize(OUT_EDGE, OUT_EDGE, FilterType::Triangle)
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
    let (dim, tint) = reading(&photo);
    let parts = parts(&photo);
    // Do even this conversion on the worker, keeping the UI thread free of pixel loops.
    for pixel in photo.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(Prepared {
        bgra: photo,
        png: png.into_inner(),
        dim,
        tint,
        parts,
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

/// `photo` blurred by `amount`, up to 1. The first steps of the slider are the smallest, since a little
/// blur changes a photo the most.
fn blurred(photo: &RenderImage, amount: f32) -> Option<Arc<RenderImage>> {
    let size = photo.size(0);
    let (width, height) = (size.width.0 as u32, size.height.0 as u32);
    let sigma = MOST_BLUR * amount.clamp(0., 1.).powi(2) * width.max(height) as f32;
    let whole =
        image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, photo.as_bytes(0)?)?;
    let smaller = (sigma / BLUR_PIXELS).max(1.);
    let of = |side: u32| ((side as f32 / smaller).round() as u32).max(1);
    let small = image::imageops::thumbnail(&whole, of(width), of(height));
    let mut soft = image::imageops::fast_blur(&small, (sigma / smaller).max(0.1));
    if smaller > 2. {
        soft = crate::bleed::smoothed(&soft);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(soft)])))
}

/// A colour of the photo with `dim` of black over it.
fn dimmed(color: [f32; 3], dim: f32) -> Hsla {
    let [r, g, b] = color.map(|c| c * (1. - dim));
    Rgba { r, g, b, a: 1. }.into()
}

struct Photo {
    image: Arc<RenderImage>,
    /// The same, blurred, and by how much.
    soft: Option<(f32, Arc<RenderImage>)>,
    dim: f32,
    tint: [f32; 3],
    /// See [`parts`].
    parts: Vec<[f32; 3]>,
    /// What they ask for behind words, for the dimming it was worked out for.
    shade: RefCell<Option<(f32, Arc<[f32]>)>>,
}

impl From<Prepared> for Photo {
    fn from(value: Prepared) -> Self {
        Self {
            image: Arc::new(RenderImage::new(vec![image::Frame::new(value.bgra)])),
            soft: None,
            dim: value.dim,
            tint: value.tint,
            parts: value.parts,
            shade: Default::default(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Operation {
    Idle,
    Loading,
    /// The system's file dialog is open.
    Choosing,
    Saving,
    Removing,
}

pub struct Backgrounds {
    path: Option<PathBuf>,
    photo: Option<Photo>,
    operation: Operation,
    /// Tells an answer that is still wanted from one that something newer replaced.
    ticket: u64,
    error: Option<&'static str>,
    adjusting: bool,
    /// The photo is being blurred. One at a time, and the last place of the slider is the one that
    /// stays.
    softening: bool,
}

struct Shared(Entity<Backgrounds>);
impl Global for Shared {}

impl Backgrounds {
    pub fn shared(cx: &mut App) -> Entity<Self> {
        if let Some(existing) = cx.try_global::<Shared>() {
            return existing.0.clone();
        }
        // A native test must not inspect or modify an installed user's photo.
        #[cfg(test)]
        let folder: Option<PathBuf> = None;
        #[cfg(not(test))]
        let folder = crate::paths::settings_folder();
        let path = folder
            .as_ref()
            .map(|folder| folder.join("browsing-photo.png"));
        let view = cx.new(|cx| Self::new(path, folder, cx));
        cx.set_global(Shared(view.clone()));
        view
    }

    fn new(path: Option<PathBuf>, settings: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            path: path.clone(),
            photo: None,
            operation: Operation::Idle,
            ticket: 0,
            error: None,
            adjusting: false,
            softening: false,
        };
        let Some(path) = path else { return this };
        let blur = crate::preferences::Preferences::get(cx).photo_blur;
        this.operation = Operation::Loading;
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    if let Some(settings) = settings {
                        if let Err(error) = forget_song_photos(&settings) {
                            log::warn!("old song photos were not removed: {error}");
                        }
                    }
                    let saved = load_derivative(&path)?;
                    // Blurred before it is first seen.
                    Ok::<_, &'static str>(saved.map(|saved| {
                        let mut photo = Photo::from(saved);
                        if blur > 0. {
                            photo.soft = blurred(&photo.image, blur).map(|soft| (blur, soft));
                        }
                        photo
                    }))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.operation = Operation::Idle;
                match saved {
                    Ok(photo) => {
                        this.photo = photo;
                        this.soften(cx);
                    }
                    Err(_) => {
                        this.error = Some("Your saved photo couldn't be read. Choose it again.")
                    }
                }
                cx.notify();
            });
        })
        .detach();
        this
    }

    pub fn has_photo(&self) -> bool {
        self.photo.is_some()
    }

    /// Whether the photo is what lies behind `route`.
    pub fn shows(&self, route: &str, theme: &Theme, cx: &App) -> bool {
        self.has_photo()
            && crate::preferences::Preferences::get(cx).photo_background
            && !solid_for_accessibility(theme)
            && browsing_route(route)
    }

    pub fn error(&self) -> Option<&'static str> {
        self.error
    }

    pub fn busy(&self) -> Option<&'static str> {
        match self.operation {
            Operation::Idle => None,
            Operation::Loading => Some("Loading photo…"),
            Operation::Choosing => Some("Choosing photo…"),
            Operation::Saving => Some("Saving photo…"),
            Operation::Removing => Some("Removing photo…"),
        }
    }

    /// Whether the bar that adjusts the background is over the page.
    pub fn adjusting(&self) -> bool {
        self.adjusting
    }

    pub fn adjust(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.adjusting != on {
            self.adjusting = on;
            if !on {
                self.error = None;
            }
            cx.notify();
        }
    }

    /// Opens the system's file dialog.
    pub fn choose(&mut self, cx: &mut Context<Self>) {
        if self.operation != Operation::Idle {
            return;
        }
        self.operation = Operation::Choosing;
        self.ticket += 1;
        let ticket = self.ticket;
        self.error = None;
        cx.notify();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose Photo".into()),
        });
        cx.spawn(async move |this, cx| {
            let answer = selection.await;
            let _ = this.update(cx, |this, cx| {
                // A picture dropped on the window meanwhile is the newer choice.
                if this.ticket != ticket {
                    return;
                }
                this.operation = Operation::Idle;
                match answer {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.take(path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => this.error = Some("The file picker couldn't open. Try again."),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes the picture at `path` the background: it is copied, kept and shown. When it can't be
    /// read or kept, the background that was there stays.
    pub fn take(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !matches!(self.operation, Operation::Idle | Operation::Choosing) {
            return;
        }
        self.ticket += 1;
        self.error = None;
        let Some(kept) = self.path.clone() else {
            self.operation = Operation::Idle;
            self.error = Some(SAVE_FAILED);
            cx.notify();
            return;
        };
        self.operation = Operation::Saving;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let taken = cx
                .background_executor()
                .spawn(async move {
                    let prepared = prepare(&read_bounded(&path)?)?;
                    save_derivative(&kept, &prepared.png)?;
                    Ok(prepared)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.operation = Operation::Idle;
                match taken {
                    Ok(prepared) => {
                        this.replace(Some(prepared.into()), cx);
                        crate::preferences::Preferences::change(cx, |kept| {
                            kept.photo_background = true;
                            // The dimming and the blur belonged to the picture before.
                            kept.photo_dim = None;
                            kept.photo_blur = 0.;
                        });
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes Goosic's copy. The listener's own file was never touched.
    pub fn remove(&mut self, cx: &mut Context<Self>) {
        if self.operation != Operation::Idle {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        self.error = None;
        self.operation = Operation::Removing;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let removed = cx
                .background_executor()
                .spawn(async move { remove_derivative(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.operation = Operation::Idle;
                match removed {
                    Ok(()) => this.replace(None, cx),
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn replace(&mut self, photo: Option<Photo>, cx: &mut Context<Self>) {
        if let Some(old) = std::mem::replace(&mut self.photo, photo) {
            cx.drop_image(old.image, None);
            if let Some((_, soft)) = old.soft {
                cx.drop_image(soft, None);
            }
        }
    }

    /// Blurs the photo as far as the slider says, away from the window's own thread. What was there
    /// stays until the next is ready.
    pub fn soften(&mut self, cx: &mut Context<Self>) {
        let to = crate::preferences::Preferences::get(cx).photo_blur;
        let Some(photo) = self.photo.as_mut().filter(|_| !self.softening) else {
            return;
        };
        if photo.soft.as_ref().map_or(0., |(at, _)| *at) == to {
            return;
        }
        if to <= 0. {
            if let Some((_, old)) = photo.soft.take() {
                cx.drop_image(old, None);
            }
            return cx.notify();
        }
        self.softening = true;
        let whole = photo.image.clone();
        cx.spawn(async move |this, cx| {
            let from = whole.clone();
            let soft = cx
                .background_executor()
                .spawn(async move { blurred(&from, to) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.softening = false;
                // Another photo may have taken its place meanwhile.
                let photo = this.photo.as_mut();
                let photo = photo.filter(|photo| Arc::ptr_eq(&photo.image, &whole));
                if let (Some(photo), Some(soft)) = (photo, soft) {
                    if let Some((_, old)) = photo.soft.replace((to, soft)) {
                        cx.drop_image(old, None);
                    }
                }
                this.soften(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The photo as it is to be seen.
    fn picture(&self) -> Option<Arc<RenderImage>> {
        let photo = self.photo.as_ref()?;
        let soft = photo.soft.as_ref().map(|(_, soft)| soft);
        Some(soft.unwrap_or(&photo.image).clone())
    }

    /// How far the photo is dimmed: where the listener put the slider, or what suits the picture.
    pub fn dim(&self, cx: &App) -> f32 {
        let own = self.photo.as_ref().map_or(0., |photo| photo.dim);
        crate::preferences::Preferences::get(cx)
            .photo_dim
            .filter(|dim| dim.is_finite())
            .unwrap_or(own)
            .clamp(0., MOST_DIM)
    }

    /// The photo's average colour as it is dimmed, for what stands on the page.
    pub fn tint(&self, cx: &App) -> Option<Hsla> {
        Some(dimmed(self.photo.as_ref()?.tint, self.dim(cx)))
    }

    /// What the words on the photo need behind them in each part of it.
    pub fn shade(&self, cx: &App) -> Option<TextShade> {
        let (photo, dim) = (self.photo.as_ref()?, self.dim(cx));
        let mut known = photo.shade.borrow_mut();
        if known.as_ref().is_none_or(|(of, _)| *of != dim) {
            let parts = photo.parts.iter();
            let parts = parts.map(|part| crate::hero::shade_on(dimmed(*part, dim)));
            *known = Some((dim, parts.collect()));
        }
        let size = photo.image.size(0);
        let framing = crate::preferences::Preferences::get(cx).photo_framing;
        Some(TextShade {
            parts: known.as_ref()?.1.clone(),
            columns: PARTS.0 as usize,
            shape: size.width.0 as f32 / size.height.0.max(1) as f32,
            covers: framing == PhotoFraming::Fill,
        })
    }

    pub fn layer(&self, cx: &App) -> Option<AnyElement> {
        let image = self.picture()?;
        let framing = crate::preferences::Preferences::get(cx).photo_framing;
        Some(framing.layer(image, self.dim(cx)))
    }

    pub fn veil(
        &self,
        scrolled: gpui::Pixels,
        size: gpui::Size<gpui::Pixels>,
        cx: &App,
    ) -> Option<AnyElement> {
        let image = self.picture()?;
        let framing = crate::preferences::Preferences::get(cx).photo_framing;
        framing.veil(image, self.dim(cx), scrolled, size)
    }

    /// A photo of one colour, kept nowhere.
    #[cfg(test)]
    pub(crate) fn hold_test_photo(&mut self, cx: &mut Context<Self>) {
        self.photo = Some(Photo {
            image: Arc::new(RenderImage::new(vec![image::Frame::new(
                RgbaImage::from_pixel(2, 2, image::Rgba([90, 120, 200, 255])),
            )])),
            soft: None,
            dim: 0.4,
            tint: [0.8, 0.5, 0.3],
            parts: vec![[0.9, 0.8, 0.6]; (PARTS.0 * PARTS.1) as usize],
            shade: Default::default(),
        });
        cx.notify();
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

/// Clarity settings replace the photo with a plain page. Performance mode keeps it: a still
/// picture costs no more than the page's own colour.
pub fn solid_for_accessibility(theme: &Theme) -> bool {
    theme.reduce_transparency || theme.increase_contrast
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

    #[test]
    fn a_blurred_photo_keeps_its_shape_and_its_light() {
        let halves = RgbaImage::from_fn(640, 320, |x, _| {
            Rgba(if x < 320 {
                [40, 40, 40, 255]
            } else {
                [200, 200, 200, 255]
            })
        });
        let photo = RenderImage::new(vec![image::Frame::new(halves)]);
        let steps = |amount: f32| {
            let soft = blurred(&photo, amount).unwrap();
            let size = soft.size(0);
            let (wide, tall) = (size.width.0 as usize, size.height.0 as usize);
            assert!((wide as f32 / tall as f32 - 2.).abs() < 0.05, "{size:?}");
            let row = &soft.as_bytes(0).unwrap()[tall / 2 * wide * 4..][..wide * 4];
            let light = |part: f32| row[(part * wide as f32) as usize * 4];
            assert!(light(0.02).abs_diff(40) < 4 && light(0.97).abs_diff(200) < 4);
            // How much of the edge there was is left close to it.
            light(0.52) - light(0.48)
        };
        let (little, half, most) = (steps(0.1), steps(0.5), steps(1.));
        assert!(little > half && half > most, "{little} {half} {most}");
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

    fn test_folder(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "goosic-photo-store-{name}-{}-{stamp}",
            std::process::id()
        ))
    }

    #[test]
    fn photo_store_unlocks_while_a_duplicate_descriptor_remains_open() {
        let temp = test_folder("lock-duplicate");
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
        let temp = test_folder("lock-nonempty");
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
        let temp = test_folder("lock-link");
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

    #[test]
    fn old_song_photos_are_forgotten_and_nothing_else_is() {
        let settings = test_folder("forget");
        let root = settings.join("song-photos");
        let (one, other) = (root.join("a".repeat(64)), root.join("b".repeat(64)));
        let foreign = root.join("someone-elses-folder");
        for folder in [&one, &other, &foreign] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join(format!("{}.png", "f".repeat(64))), b"copy").unwrap();
        }
        let untouched = other.join("original.png");
        fs::write(&untouched, b"original").unwrap();
        let photo = settings.join("browsing-photo.png");
        fs::write(&photo, b"browsing").unwrap();

        // Another copy of Goosic is at work: nothing goes until it is done.
        let lock = photo_store_lock(&settings).unwrap();
        assert_eq!(forget_song_photos(&settings), Err(PHOTO_BUSY));
        assert!(one.exists());
        drop(lock);

        forget_song_photos(&settings).unwrap();
        assert!(!one.exists());
        assert_eq!(fs::read_dir(&other).unwrap().count(), 1);
        assert!(untouched.exists() && photo.exists());
        assert_eq!(fs::read_dir(&foreign).unwrap().count(), 1);
        forget_song_photos(&settings).unwrap();
        fs::remove_dir_all(&settings).unwrap();
        forget_song_photos(&settings).unwrap();
        assert!(!settings.exists());
    }

    #[cfg(unix)]
    #[test]
    fn forgetting_old_song_photos_follows_no_link() {
        use std::os::unix::fs::symlink;
        let settings = test_folder("forget-link");
        let root = settings.join("song-photos");
        let outside = settings.join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let original = outside.join(format!("{}.png", "f".repeat(64)));
        fs::write(&original, b"outside").unwrap();
        symlink(&outside, root.join("b".repeat(64))).unwrap();
        forget_song_photos(&settings).unwrap();
        assert!(original.exists());
        fs::remove_dir_all(&settings).unwrap();
    }

    #[test]
    fn a_photo_stays_visible_and_text_stays_readable_on_it() {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        for level in [255u8, 200, 130] {
            let photo = RgbaImage::from_pixel(90, 60, Rgba([level, level, level, 255]));
            let (dim, tint) = reading(&photo);
            assert!((tint[0] - f32::from(level) / 255.).abs() < 0.01);
            let page = f32::from(level) / 255. * (1. - dim);
            // The first version left less than a tenth of a bright photo to see.
            assert!(1. - dim > 0.35, "{level}: {dim}");
            let quiet = 0.8 + 0.2 * page;
            let ratio = (linear(quiet) + 0.05) / (linear(page) + 0.05);
            assert!(ratio >= 4.5, "{level}: {ratio}");
        }
        // A dark photo is hardly dimmed at all.
        let night = RgbaImage::from_pixel(4, 4, Rgba([20, 20, 40, 255]));
        assert_eq!(reading(&night).0, FIRST_DIM.0);
    }

    #[test]
    fn a_large_photo_is_kept_small_and_opaque() {
        let source = RgbaImage::from_fn(3000, 1200, |x, _| Rgba([(x % 256) as u8, 9, 90, 0]));
        let prepared = prepare(&png(source)).unwrap();
        let clean = image::load_from_memory(&prepared.png).unwrap().to_rgba8();
        assert_eq!(clean.dimensions(), (OUT_EDGE, 1024));
        assert!(clean.pixels().all(|p| p.0[3] == 255));
        // What is drawn is what was kept, in GPUI's order.
        let (drawn, kept) = (prepared.bgra.get_pixel(7, 7), clean.get_pixel(7, 7));
        assert_eq!([drawn[2], drawn[1], drawn[0]], [kept[0], kept[1], kept[2]]);
    }

    #[gpui::test]
    fn a_picture_is_shown_and_kept_at_once_and_a_bad_one_changes_nothing(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::preferences::Preferences;
        let folder = test_folder("take");
        fs::create_dir_all(&folder).unwrap();
        let (kept, picture) = (folder.join("browsing-photo.png"), folder.join("mine.png"));
        let bytes = png(RgbaImage::from_pixel(2, 2, Rgba([10, 220, 30, 255])));
        fs::write(&picture, &bytes).unwrap();
        cx.update(Preferences::hold);
        let view = cx.update(|cx| cx.new(|cx| Backgrounds::new(Some(kept.clone()), None, cx)));
        cx.run_until_parked();
        cx.update(|cx| {
            Preferences::change(cx, |kept| {
                kept.photo_background = false;
                kept.photo_dim = Some(0.9);
            })
        });
        view.update(cx, |view, cx| view.take(picture.clone(), cx));
        cx.run_until_parked();
        assert!(kept.exists());
        view.read_with(cx, |view, cx| {
            assert!(view.shows("home", &Theme::new(true), cx));
            assert!(!view.shows("settings", &Theme::new(true), cx));
            // The slider's old place was for another picture.
            assert!(view.dim(cx) < 0.9 && view.busy().is_none());
        });

        let saved = fs::read(&kept).unwrap();
        let words = folder.join("notes.txt");
        fs::write(&words, b"not a picture").unwrap();
        view.update(cx, |view, cx| view.take(words, cx));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.error(), Some(INVALID_IMAGE));
            assert!(view.has_photo());
        });
        assert_eq!(fs::read(&kept).unwrap(), saved);

        view.update(cx, |view, cx| view.remove(cx));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.has_photo() && view.error().is_none())
        });
        assert!(!kept.exists());
        assert_eq!(fs::read(&picture).unwrap(), bytes);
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
        assert!(!solid_for_accessibility(&theme));
        theme.reduce_transparency = true;
        assert!(solid_for_accessibility(&theme));
        theme.reduce_transparency = false;
        theme.increase_contrast = true;
        assert!(solid_for_accessibility(&theme));
    }
}

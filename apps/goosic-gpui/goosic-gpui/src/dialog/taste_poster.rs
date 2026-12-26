//! A local, opaque PNG: only the labels the listener saw, never a URL, cover or account field.
use gpui::{size, DevicePixels, RenderImage, SvgRenderer, SvgSize, SvgTextFont};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use std::{fmt::Write as _, io::Write as _, path::Path, sync::Arc};

const WIDTH: u32 = 960;
const ROW_H: u32 = 76;
const FAMILY: &str = "IBM Plex Sans, sans-serif";

pub(super) struct Poster {
    pub(super) frame: Arc<RenderImage>,
    pub(super) png: Arc<[u8]>,
    pub(super) alt: String,
    pub(super) height: u32,
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// User-entered labels appear only as escaped text nodes. All geometry, paint and asset references
/// are fixed constants. A long label gets a second line where possible; smaller type never clips.
fn design(labels: &[String], measure: impl Fn(&str) -> Option<f32>) -> Option<(String, u32)> {
    if !(1..=8).contains(&labels.len()) {
        return None;
    }
    let height = 208 + ROW_H * labels.len() as u32 + 48;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}">
<defs><linearGradient id="bg" x2="1" y2="1" gradientUnits="objectBoundingBox"><stop stop-color="#172747"/><stop offset=".56" stop-color="#172237"/><stop offset="1" stop-color="#0d1424"/></linearGradient><linearGradient id="ink"><stop stop-color="#90b9fc"/><stop offset="1" stop-color="#6885ad"/></linearGradient></defs>
<rect width="{WIDTH}" height="{height}" fill="url(#bg)"/>
<g fill="none" stroke="#8bb4e7" opacity=".23" stroke-width="2"><circle cx="907" cy="-33" r="188"/><circle cx="907" cy="-33" r="162"/><circle cx="907" cy="-33" r="136"/><circle cx="907" cy="-33" r="110"/></g>
<g font-family="{FAMILY}" fill="#f6f8ff"><text x="56" y="63" font-size="24" font-weight="600" letter-spacing="1">Goosic</text>
<text x="52" y="143" font-size="64" font-weight="700">My Taste Card</text>
<text x="57" y="181" fill="#bdcbe0" font-size="23">{} {}</text>"##,
        labels.len(),
        if labels.len() == 1 {
            "favorite"
        } else {
            "favorites"
        }
    );
    for (index, label) in labels.iter().enumerate() {
        let y = 208 + ROW_H * index as u32;
        let available = 771.;
        let metrics = |s: &str| -> Option<f32> {
            let w = measure(s)?;
            (w.is_finite() && w > 0.).then_some(w)
        };
        let width = metrics(label)?;
        // Prefer a break at a real word boundary near the centre. An unbroken label stays whole.
        let split = (width > available)
            .then(|| {
                label
                    .char_indices()
                    .filter(|(i, c)| *i > 0 && c.is_whitespace())
                    .min_by_key(|(i, _)| i.abs_diff(label.len() / 2))
                    .map(|(i, _)| label.split_at(i))
            })
            .flatten();
        let _ = write!(
            svg,
            r##"<rect x="56" y="{}" width="42" height="39" rx="13" fill="#2a3952"/><text x="77" y="{}" text-anchor="middle" fill="#b7cdf2" font-size="20">{:02}</text>"##,
            y + 17,
            y + 44,
            index + 1
        );
        let mut line = |s: &str, baseline: u32, base: f32| -> Option<()> {
            let s = s.trim();
            let advance = metrics(s)?;
            let font = base.min((30. * available / advance).min(30.));
            let _ = write!(
                svg,
                r##"<text x="122" y="{baseline}" font-size="{font:.2}" font-weight="500">{}</text>"##,
                escape(s)
            );
            Some(())
        };
        match split {
            Some((first, rest)) => {
                line(first, y + 28, 26.)?;
                line(rest, y + 59, 26.)?;
            }
            None => line(label, y + 47, 30.)?,
        }
    }
    let _ = write!(
        svg,
        r##"</g><rect x="56" y="{}" width="54" height="3" rx="1.5" fill="url(#ink)"/></svg>"##,
        height - 25
    );
    Some((svg, height))
}

pub(super) fn render(renderer: SvgRenderer, labels: &[String]) -> Option<Poster> {
    let font = SvgTextFont {
        family: FAMILY,
        size: 30.,
        weight: "500",
        style: "normal",
    };
    let (svg, height) = design(labels, |s| renderer.measure_text_width(s, &font).ok())?;
    let tree = renderer.parse_svg(svg.as_bytes()).ok()?;
    let frame = renderer
        .render_parsed(
            &tree,
            SvgSize::ExactSize(size(
                DevicePixels(WIDTH as i32),
                DevicePixels(height as i32),
            )),
        )
        .ok()?;
    // The entire canvas is opaque. Goosic displays GPUI's BGRA frame and encodes those very same
    // pixels as RGB PNG; no embedded text, external graphics, EXIF, profile or identifying fields.
    let bgra = frame.as_bytes(0)?;
    if bgra.len() != WIDTH as usize * height as usize * 4 {
        return None;
    }
    let rgb = bgra
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect::<Vec<_>>();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgb, WIDTH, height, ExtendedColorType::Rgb8)
        .ok()?;
    Some(Poster {
        frame,
        png: png.into(),
        alt: format!("Taste Card image: {}", labels.join("; ")),
        height,
    })
}

/// Publish whole or not at all, and never replace an existing file (including a symlink).
/// A filesystem without no-clobber hard-link publication refuses the export.
pub(super) fn save_new(path: &Path, png: &[u8]) -> Result<(), &'static str> {
    const FAILED: &str = "Couldn't save the image. Choose a new PNG file in a local folder.";
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err("Choose a filename ending in .png.");
    }
    let stage = path.with_file_name(format!(".goosic-taste-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&stage).map_err(|_| FAILED)?;
    let written = file.write_all(png).and_then(|_| crate::files::sync(&file));
    drop(file);
    let result = written.and_then(|_| std::fs::hard_link(&stage, path));
    let cleanup = std::fs::remove_file(&stage);
    if cleanup.is_err() {
        return Err("Couldn't clean up the temporary PNG. Check the chosen folder.");
    }
    result.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            "That file already exists. Choose a different name."
        } else {
            FAILED
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_only_uses_escaped_labels_and_keeps_long_picks() {
        let labels = vec![
            "<image href='private'/> & friends".into(),
            "A long chosen label with a deliberate middle break".into(),
        ];
        let (svg, h) = design(&labels, |s| Some(s.chars().count() as f32 * 23.)).unwrap();
        assert!(svg.contains("&lt;image href='private'/&gt; &amp; friends"));
        assert!(!svg.contains("<image"));
        assert!(!svg.contains("<script"));
        assert!(svg.contains("2 favorites"));
        assert!(svg.contains("middle break"));
        assert_eq!(h, 408);
        assert!(design(&[], |_| Some(10.)).is_none());
        assert!(design(&vec![String::from("X"); 9], |_| Some(10.)).is_none());
        assert!(design(&labels, |_| Some(f32::NAN)).is_none());
    }
    #[test]
    fn the_preview_and_png_share_the_same_pixels() {
        let labels = ["Morning air", "Luz del lago", "Night drive"].map(String::from);
        let p = render(SvgRenderer::new(Arc::new(())), &labels).unwrap();
        let image = image::load_from_memory_with_format(&p.png, image::ImageFormat::Png)
            .unwrap()
            .into_rgb8();
        assert_eq!(image.dimensions(), (WIDTH, 484));
        let pixels = p.frame.as_bytes(0).unwrap();
        assert_eq!(image.pixels().count(), pixels.len() / 4);
        for (rgb, bgra) in image.pixels().zip(pixels.chunks_exact(4)) {
            assert_eq!(rgb.0, [bgra[2], bgra[1], bgra[0]]);
            assert_eq!(bgra[3], 255);
        }
    }

    #[test]
    fn saved_bytes_are_exact_and_an_existing_name_is_never_replaced() {
        let dir = std::env::temp_dir().join(format!("goosic-taste-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let p = dir.join("chosen.PNG");
        save_new(&p, b"synthetic").unwrap();
        assert!(save_new(&p, b"other").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"synthetic");
        assert!(save_new(&dir.join("wrong.txt"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

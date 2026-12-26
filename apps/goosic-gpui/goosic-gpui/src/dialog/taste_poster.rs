//! The card as a picture: an opaque PNG of the names the listener saw, never a URL, cover or
//! account field.
//!
//! It is set like a sleeve and like the full player's lyrics: large white words, low on a soft
//! field of colour, with nothing between them. The colours come from the labels themselves, so
//! the same picks always make the same card.
use crate::fonts::PosterFonts;
use goosic_shell_support::taste_card::Line;
use gpui::{size, DevicePixels, RenderImage, SvgRenderer, SvgSize, SvgTextFont};
use image::{codecs::png::PngEncoder, ExtendedColorType, Frame, ImageEncoder, RgbaImage};
use std::{
    fmt::Write as _,
    io::Write as _,
    path::Path,
    sync::{Arc, LazyLock},
};
use unicode_segmentation::UnicodeSegmentation;

/// Four by five, the tallest picture that phones and social pages show whole.
pub(super) const WIDTH: u32 = 1080;
pub(super) const HEIGHT: u32 = 1350;
const MARGIN: f32 = 88.;
const FAMILY: &str = "IBM Plex Sans, sans-serif";
/// The largest that fits is used, so one pick fills the card and eight long ones still fit whole.
const SIZES: [f32; 14] = [
    104., 92., 82., 74., 66., 59., 52., 46., 41., 36., 32., 28., 24., 21.,
];
/// From here down a word wider than the card is broken; above, the words get smaller instead.
const BREAKS_WORDS_FROM: f32 = 46.;
const LINE: f32 = 1.14;
/// Whose song it is, under its title: this part of the title's size, and never too small to read.
const BY: f32 = 0.52;
const BY_LEAST: f32 = 20.;
const BETWEEN: f32 = 0.42;
/// The room for the picks: under the mark, and over the foot with a line for the card's name.
const PICKS_TOP: f32 = 190.;
const PICKS_BOTTOM: f32 = HEIGHT as f32 - 160.;

/// Sleeve colours in their order round the wheel, each deep enough that white is at least 4.5 to 1 on it, and so on any mix of
/// them. They are content, as artwork is, and not a colour of Goosic's own.
const COLOURS: [[u8; 3]; 10] = [
    [0xA6, 0x2B, 0x3A],
    [0xA3, 0x47, 0x1C],
    [0x86, 0x62, 0x14],
    [0x4F, 0x6E, 0x2C],
    [0x1F, 0x6E, 0x56],
    [0x15, 0x68, 0x7E],
    [0x2B, 0x5C, 0xA6],
    [0x5B, 0x4B, 0xA8],
    [0x86, 0x3A, 0x86],
    [0xA4, 0x31, 0x62],
];
/// Where each colour after the ground lies, and how far it reaches.
const PLACES: [(f32, f32, f32); 3] = [
    (1010., 160., 900.),
    (60., 1240., 860.),
    (1060., 1190., 760.),
];

/// GPUI's own renderer draws only a regular weight, and on each system from another family. The
/// card has its own faces, so that it is the same picture on macOS, Windows and Linux.
static RENDERER: LazyLock<SvgRenderer> = LazyLock::new(|| SvgRenderer::new(Arc::new(PosterFonts)));

pub(super) struct Poster {
    /// The PNG's own pixels, made smaller for the screen.
    pub(super) preview: Arc<RenderImage>,
    pub(super) png: Arc<[u8]>,
    pub(super) alt: String,
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn by_size(size: f32) -> f32 {
    (size * BY).max(BY_LEAST)
}

/// The colour a label brings, the same every time and on every system.
fn colour(label: &str) -> usize {
    let hash = label.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    (hash % COLOURS.len() as u64) as usize
}

/// The ground, which is the first pick's, and the three colours over it. The next picks choose
/// those from the ground's neighbours on the wheel, so that a card is of one mood and never a
/// rainbow, and no colour comes twice.
fn palette(labels: &[Line]) -> [usize; 4] {
    let ground = labels.first().map_or(0, |line| colour(&line.label));
    let mut near = vec![1, COLOURS.len() - 1, 2, COLOURS.len() - 2, 3];
    let mut next = |place: usize| {
        let at = labels.get(place).map_or(0, |line| colour(&line.label));
        (ground + near.remove(at % near.len())) % COLOURS.len()
    };
    [ground, next(1), next(2), next(3)]
}

/// A label's words with their widths at a size of one.
struct Words {
    space: f32,
    words: Vec<(String, f32)>,
}

impl Words {
    fn new(label: &str, measure: &impl Fn(&str) -> Option<f32>) -> Option<Self> {
        let wide = |text: &str| measure(text).filter(|w| w.is_finite() && *w >= 0.);
        let words = label
            .split_whitespace()
            .map(|word| Some((word.to_owned(), wide(word)?)))
            .collect::<Option<Vec<_>>>()?;
        // A space at the end of a line has no width, so it is what two letters lose without it.
        let space = (wide("n n")? - wide("nn")?).max(0.);
        (!words.is_empty()).then_some(Self { space, words })
    }

    /// The same number of lines, of more even lengths, so that no last word is left alone.
    fn balanced(
        &self,
        size: f32,
        available: f32,
        measure: &impl Fn(&str) -> Option<f32>,
    ) -> Option<Vec<String>> {
        let mut best = self.lines(size, available, measure)?;
        let widest = self.words.iter().map(|word| word.1).fold(0., f32::max) * size;
        for part in 1..=20 {
            let narrower = available * (1. - part as f32 * 0.025);
            if best.len() == 1 || widest > narrower {
                break;
            }
            let lines = self.lines(size, narrower, measure)?;
            if lines.len() > best.len() {
                break;
            }
            best = lines;
        }
        Some(best)
    }

    /// The lines at a `size`, or nothing when a word is wider than the card and may not break.
    fn lines(
        &self,
        size: f32,
        available: f32,
        measure: &impl Fn(&str) -> Option<f32>,
    ) -> Option<Vec<String>> {
        let room = available / size;
        let mut lines: Vec<(String, f32)> = Vec::new();
        for (word, width) in &self.words {
            if let Some((line, used)) = lines.last_mut() {
                if *used + self.space + width <= room {
                    line.push(' ');
                    line.push_str(word);
                    *used += self.space + width;
                    continue;
                }
            }
            if *width <= room {
                lines.push((word.clone(), *width));
                continue;
            }
            if size > BREAKS_WORDS_FROM {
                return None;
            }
            // Between whole characters as people see them, never inside one.
            let mut part = String::new();
            let mut used = 0.;
            for piece in word.graphemes(true) {
                let whole = format!("{part}{piece}");
                let width = measure(&whole).filter(|w| w.is_finite())?;
                if width > room && !part.is_empty() {
                    lines.push((std::mem::take(&mut part), used));
                    part = piece.to_owned();
                    used = measure(piece).filter(|w| w.is_finite())?;
                } else {
                    part = whole;
                    used = width;
                }
            }
            lines.push((part, used));
        }
        Some(lines.into_iter().map(|(line, _)| line).collect())
    }
}

/// A pick set at one size: its lines, and those of whose it is.
type Set = (Vec<String>, Vec<String>);

/// Names appear only as escaped text nodes. All geometry, paint and asset references
/// are fixed constants. A long label wraps, and every label is shown whole.
fn design(labels: &[Line], measure: impl Fn(&str) -> Option<f32>) -> Option<String> {
    if !(1..=8).contains(&labels.len()) {
        return None;
    }
    let available = (WIDTH as f32 - 2. * MARGIN) * 0.98;
    let words = labels
        .iter()
        .map(|line| {
            let by = match &line.by {
                Some(by) => Some(Words::new(by, &measure)?),
                None => None,
            };
            Some((Words::new(&line.label, &measure)?, by))
        })
        .collect::<Option<Vec<_>>>()?;
    let height = |size: f32, picks: &[Set]| {
        let lines: usize = picks.iter().map(|pick| pick.0.len()).sum();
        let by: usize = picks.iter().map(|pick| pick.1.len()).sum();
        size * (LINE * lines as f32 + BETWEEN * (picks.len() - 1) as f32)
            + by_size(size) * LINE * by as f32
    };
    let (font, picks) = SIZES.into_iter().find_map(|size| {
        let picks = words
            .iter()
            .map(|(label, by)| {
                let label = label.balanced(size, available, &measure)?;
                let by = match by {
                    Some(by) => by.balanced(by_size(size), available, &measure)?,
                    None => Vec::new(),
                };
                Some((label, by))
            })
            .collect::<Option<Vec<Set>>>()?;
        (height(size, &picks) <= PICKS_BOTTOM - PICKS_TOP).then_some((size, picks))
    })?;

    let hex = |at: usize| {
        let [r, g, b] = COLOURS[at];
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let [ground, over @ ..] = palette(labels);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}"><defs>"##
    );
    for (index, (at, (x, y, reach))) in over.into_iter().zip(PLACES).enumerate() {
        let paint = hex(at);
        let _ = write!(
            svg,
            r##"<radialGradient id="c{index}" gradientUnits="userSpaceOnUse" cx="{x}" cy="{y}" r="{reach}">"##
        );
        // Eased at both ends: a straight ramp shows where it starts and where it stops.
        for step in 0..=8 {
            let part = step as f32 / 8.;
            let left = 1. - part * part * (3. - 2. * part);
            let _ = write!(
                svg,
                r##"<stop offset="{part}" stop-color="{paint}" stop-opacity="{left:.4}"/>"##
            );
        }
        svg.push_str("</radialGradient>");
    }
    let _ = write!(
        svg,
        r##"</defs><rect width="{WIDTH}" height="{HEIGHT}" fill="{}"/>"##,
        hex(ground)
    );
    for index in 0..over.len() {
        let _ = write!(
            svg,
            r##"<rect width="{WIDTH}" height="{HEIGHT}" fill="url(#c{index})"/>"##
        );
    }
    // Goosic's play mark and name at the head, the card's own name at its foot.
    let foot = HEIGHT as f32 - MARGIN;
    let _ = write!(
        svg,
        r##"<g fill="#fff" font-family="{FAMILY}"><path d="M92 92v32l28-16z" stroke="#fff" stroke-width="8" stroke-linejoin="round"/><text x="140" y="120" font-size="34" font-weight="700">Goosic</text><text x="{MARGIN}" y="{foot}" font-size="34" font-weight="500">My Taste Card</text>"##
    );
    let mut y = PICKS_BOTTOM - height(font, &picks);
    for (label, by) in picks {
        for (lines, size, weight) in [(label, font, 700), (by, by_size(font), 500)] {
            for line in lines {
                // The line's own box, with the letters set in its middle.
                let _ = write!(
                    svg,
                    r##"<text x="{MARGIN}" y="{:.1}" font-size="{size}" font-weight="{weight}">{}</text>"##,
                    y + size * 0.92,
                    escape(&line)
                );
                y += size * LINE;
            }
        }
        y += font * BETWEEN;
    }
    svg.push_str("</g></svg>");
    Some(svg)
}

fn spoken(line: &Line) -> String {
    match &line.by {
        Some(by) => format!("{}, {by}", line.label),
        None => line.label.clone(),
    }
}

/// Draws the card, and its preview `across` device pixels wide.
pub(super) fn render(labels: &[Line], across: u32) -> Option<Poster> {
    const MEASURED_AT: f32 = 100.;
    let renderer = &*RENDERER;
    let font = SvgTextFont {
        family: FAMILY,
        size: MEASURED_AT,
        weight: "700",
        style: "normal",
    };
    let svg = design(labels, |text| {
        let width = renderer.measure_text_width(text, &font).ok()?;
        Some(width / MEASURED_AT)
    })?;
    let tree = renderer.parse_svg(svg.as_bytes()).ok()?;
    let frame = renderer
        .render_parsed(
            &tree,
            SvgSize::ExactSize(size(
                DevicePixels(WIDTH as i32),
                DevicePixels(HEIGHT as i32),
            )),
        )
        .ok()?;
    // The entire canvas is opaque. The PNG is these pixels as RGB, and the preview is the same
    // pixels again, made smaller; no embedded text, external graphics, EXIF, profile or
    // identifying fields.
    let bgra = frame.as_bytes(0)?;
    if bgra.len() != WIDTH as usize * HEIGHT as usize * 4 {
        return None;
    }
    let rgb = bgra
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect::<Vec<_>>();
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&rgb, WIDTH, HEIGHT, ExtendedColorType::Rgb8)
        .ok()?;
    Some(Poster {
        preview: preview(bgra, across)?,
        png: png.into(),
        alt: format!(
            "Taste Card image: {}",
            labels.iter().map(spoken).collect::<Vec<_>>().join("; ")
        ),
    })
}

/// Drawn at the size it is shown. GPUI samples a picture once a pixel, so letters from one three
/// times too large would come out ragged. The channels stay in GPUI's order.
fn preview(bgra: &[u8], across: u32) -> Option<Arc<RenderImage>> {
    let across = across.clamp(1, WIDTH);
    let whole = RgbaImage::from_raw(WIDTH, HEIGHT, bgra.to_vec())?;
    let filter = image::imageops::FilterType::Triangle;
    let small = image::imageops::resize(&whole, across, across * HEIGHT / WIDTH, filter);
    Some(Arc::new(RenderImage::new([Frame::new(small)])))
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

    /// Every character two thirds as wide as the letters are high.
    fn plain(text: &str) -> Option<f32> {
        Some(text.chars().count() as f32 * 0.66)
    }

    fn cards(labels: &[&str]) -> Vec<Line> {
        let line = |label: &&str| Line {
            label: (*label).to_owned(),
            by: None,
        };
        labels.iter().map(line).collect()
    }

    /// The words of each line, and how large they are.
    fn lines(svg: &str) -> Vec<(String, f32)> {
        svg.split("<text ")
            .skip(3)
            .map(|line| {
                let size = line.split("font-size=\"").nth(1).unwrap();
                let size = size.split('"').next().unwrap().parse().unwrap();
                let text = line.split('>').nth(1).unwrap();
                (text.split('<').next().unwrap().to_owned(), size)
            })
            .collect()
    }

    #[test]
    fn labels_are_only_ever_escaped_words() {
        let labels = cards(&["<image href='private'/> & friends", "Another"]);
        let svg = design(&labels, plain).unwrap();
        assert!(svg.contains("&lt;image"));
        assert!(svg.contains("href='private'/&gt;"));
        assert!(svg.contains("&amp;"));
        assert!(!svg.contains("<image"));
        assert!(!svg.contains("<script"));
        assert!(design(&[], plain).is_none());
        assert!(design(&cards(&["X"; 9]), plain).is_none());
        assert!(design(&labels, |_| Some(f32::NAN)).is_none());
    }

    #[test]
    fn every_label_is_shown_whole_and_inside_the_card() {
        let sentence =
            "A label as long as one may be, and it has quite a few words in it, eighty of it";
        let unbroken = "W".repeat(80);
        for labels in [
            cards(&["Hi"]),
            cards(&[sentence]),
            cards(&[&unbroken]),
            cards(&[sentence; 8]),
            cards(&[unbroken.as_str(); 8]),
        ] {
            // As wide as the widest letters are.
            let wide = |text: &str| Some(text.chars().count() as f32 * 0.93);
            let svg = design(&labels, wide).unwrap();
            let lines = lines(&svg);
            let squeezed = |text: &str| text.replace(' ', "");
            let whole: String = labels.iter().map(|line| line.label.as_str()).collect();
            let shown: String = lines.iter().map(|(text, _)| squeezed(text)).collect();
            assert_eq!(shown, squeezed(&whole));
            for (text, size) in lines {
                let end = MARGIN + wide(&text).unwrap() * size;
                assert!(end <= WIDTH as f32 - MARGIN, "{text}");
            }
            for y in svg.split(" y=\"").skip(1) {
                let y: f32 = y.split('"').next().unwrap().parse().unwrap();
                assert!((MARGIN..=HEIGHT as f32 - MARGIN).contains(&y));
            }
        }
    }

    #[test]
    fn fewer_picks_are_set_larger() {
        let size = |count| {
            lines(&design(&cards(&["Morning air by the lake"; 8][..count]), plain).unwrap())[0].1
        };
        assert_eq!(size(1), SIZES[0]);
        assert!(size(4) <= size(1));
        assert!(size(8) < size(4));
    }

    #[test]
    fn whose_song_it_is_stands_smaller_under_its_title_and_fits_with_eight() {
        let with = |label: &str, by: &str| Line {
            label: label.into(),
            by: Some(by.into()),
        };
        let shown = lines(&design(&[with("Morning air", "The Lake")], plain).unwrap());
        assert_eq!([&shown[0].0, &shown[1].0], ["Morning air", "The Lake"]);
        assert!(shown[1].1 < shown[0].1 * 0.6);
        let long = with(&"W".repeat(80), &"W".repeat(60));
        let svg = design(&vec![long; 8], |text| {
            Some(text.chars().count() as f32 * 0.93)
        });
        assert!(svg.is_some(), "eight of the longest still fit");
    }

    #[test]
    fn no_last_word_is_left_alone() {
        let svg = design(&cards(&["Morning air by the lake"]), |text| {
            Some(text.chars().count() as f32 * 0.5)
        })
        .unwrap();
        let shown: Vec<_> = lines(&svg).into_iter().map(|(text, _)| text).collect();
        assert_eq!(shown, ["Morning air", "by the lake"]);
    }

    #[test]
    fn a_word_breaks_between_whole_characters() {
        let label = "👩‍👩‍👧".repeat(26);
        let svg = design(&cards(&[&label]), |text| {
            Some(text.graphemes(true).count() as f32 * 1.4)
        })
        .unwrap();
        for (text, _) in lines(&svg) {
            assert_eq!(text.replace("👩‍👩‍👧", ""), "");
        }
    }

    #[test]
    fn white_words_can_be_read_on_every_colour_and_no_card_repeats_one() {
        let linear = |channel: u8| {
            let part = f32::from(channel) / 255.;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        for [r, g, b] in COLOURS {
            let light = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
            let contrast = 1.05 / (light + 0.05);
            assert!(contrast >= 4.5, "{r:02x}{g:02x}{b:02x} {contrast}");
        }
        for labels in [
            cards(&["One"]),
            cards(&["Same"; 8]),
            cards(&["A", "B", "C"]),
        ] {
            let mut chosen = palette(&labels).to_vec();
            assert_eq!(chosen, palette(&labels));
            chosen.sort_unstable();
            chosen.dedup();
            assert_eq!(chosen.len(), 4);
        }
    }

    #[test]
    fn the_preview_is_the_saved_picture() {
        let labels = cards(&["Morning air", "Luz del lago", "Night drive"]);
        // At the card's own size nothing is made smaller, so the two can be held side by side.
        let whole = render(&labels, WIDTH).unwrap();
        let image = image::load_from_memory_with_format(&whole.png, image::ImageFormat::Png)
            .unwrap()
            .into_rgb8();
        assert_eq!(image.dimensions(), (WIDTH, HEIGHT));
        let pixels = whole.preview.as_bytes(0).unwrap();
        assert_eq!(image.pixels().count(), pixels.len() / 4);
        for (rgb, bgra) in image.pixels().zip(pixels.chunks_exact(4)) {
            assert_eq!(rgb.0, [bgra[2], bgra[1], bgra[0]]);
            assert_eq!(bgra[3], 255);
        }
        let shown = render(&labels, 264).unwrap();
        assert_eq!(shown.png, whole.png);
        let size = shown.preview.size(0);
        assert_eq!((size.width.0, size.height.0), (264, 330));
    }

    #[test]
    fn the_cards_own_faces_draw_its_words() {
        let font = |weight| SvgTextFont {
            family: FAMILY,
            size: 100.,
            weight,
            style: "normal",
        };
        let width = |weight| {
            RENDERER
                .measure_text_width("Morning air", &font(weight))
                .unwrap()
        };
        assert!(width("700") > width("500"));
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
